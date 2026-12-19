//! Component inlining: uses become the used component's view, props become
//! the use's argument expressions, and names the child binds are renamed
//! apart so an argument expression from the parent can never be captured.
//!
//! Purely syntactic, so both type inference (which needs to see a handler's
//! real call site through a prop) and lowering run on the same expansion.
//!
//! LLP 1017 P4a/P4b live here too: an `inject` is filled from the nearest
//! enclosing component's `provide` section on the way down (the compiler's
//! context — no runtime lookup, a missing provider a refusal; LLP
//! 1035.005.000 D9), and a `slot` component's
//! `children` node is replaced by the nodes indented under its use, inlined
//! in the *use site's* scope — afresh at each `children` node, under the
//! region arms around it, so each place a fill renders is its own instance
//! with its own state (owned by the arm around that `children`).

use crate::ast::{
    Action, Attr, Binding, Component, Expr, File, MutationDecl, Node, Param, ResourceDecl, Stmt,
    StmtMatchArm, TypeExpr,
};
use crate::notfound::{implicit_notfound, implicit_notfound_view};
use crate::parser::SyntaxError;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

pub mod calls;
mod derives;
mod owned;
pub mod routes;
mod subst;
#[cfg(test)]
mod tests;
mod use_node;
mod vnext;

pub use derives::resolved_derives;
pub use subst::subst_values;
use subst::{renamed_locals, subst_expr, subst_stmts, Subst};

fn err<T>(
    id: &'static str,
    message: impl Into<String>,
    span: crate::Span,
) -> Result<T, SyntaxError> {
    Err(SyntaxError {
        id,
        message: message.into(),
        span,
    })
}

/// A name use `n` gives a child's declaration. `#` cannot
/// appear in an authored identifier, so no author's name can collide with it.
pub fn lifted(name: &str, n: u32) -> String {
    format!("{name}#{n}")
}

/// The sources a child may read itself: the device's facts, which hold no
/// app data and open no request, the same for every instance.
pub const DEVICE_FACTS: &[&str] = &["exactViewport", "exactPage"];

/// Whether `r` reads a device fact, gated or not, as a child may declare.
pub fn device_fact(r: &ResourceDecl) -> bool {
    // A literal element id names the same mounted box in every use.
    let shared = (DEVICE_FACTS.contains(&r.source.as_str()) && r.args.is_empty())
        || (matches!(r.source.as_str(), "exactGeometry" | "exactNativeChain")
            && matches!(r.args.as_slice(), [Expr::Str(..)]));
    shared && r.placeholder.is_none() && r.each.is_none() && r.pages.is_none()
}

/// Whether `r` reads an ungated device fact, which every instance shares.
/// A gated one is its instance's own: its gate reads the instance's props.
pub fn reads_device(r: &ResourceDecl) -> bool {
    device_fact(r) && r.gate.is_none()
}

/// The root's name for child `component`'s device-fact resource `name`:
/// one for every instance, as the answer is. `@` cannot appear in an
/// authored identifier.
pub fn hoisted(component: &str, name: &str) -> String {
    format!("{name}@{component}")
}

/// The root's view with every component use inlined.
pub fn inline(file: &File) -> Result<Vec<Node>, SyntaxError> {
    Ok(expand(file)?.root.view)
}

/// The expanded root (LLP 1017 P4c): its view inlined, plus the
/// `state`s and `action`s of every stateful child use, renamed apart with
/// the use's number, each owned by the instance it belongs to ([`Owner`]);
/// a child's `derive` is substituted at each read in this view. Lowering may
/// replace those reads with loads of one executable row per use.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Expanded {
    /// The root, with the children's declarations appended.
    pub root: Component,
    /// At-read instance expressions available for sharing during lowering.
    pub thunks: Vec<Thunk>,
    /// For each of `root.states`, what owns it.
    pub owners: Vec<Owner>,
    /// Every component instantiation, in the order the inliner expanded
    /// them; entry 0 is the root (LLP 1035.005 D3). An element's
    /// `instance` and the two vectors below index it.
    pub instances: Vec<Instance>,
    /// Instance indices in a separately expanded shared body are local to that body.
    pub body_instances: BTreeMap<String, Vec<Instance>>,
    /// For each of `root.states`, the instance whose component declared it
    /// (0 for the root's own; a lifted `name#N` names its child's).
    pub state_instances: Vec<u32>,
    /// For each of `root.actions`, the same.
    pub action_instances: Vec<u32>,
    /// Each curried argument a body call reads that is still, as substituted,
    /// at the span its calling use wrote (`Leaf(go=run("hello"))`), by the
    /// hidden capture parameter carrying it, with that use's owner.
    pub curried_args: BTreeMap<String, (Expr, Owner)>,
    /// Curried arguments omitted from at least one sibling's signature.
    /// A handler for that sibling can still supply their scope for inference.
    pub sibling_captures: BTreeMap<String, Expr>,
    /// Each region tag's declaring instance, for compile-time cost reports.
    pub region_instances: BTreeMap<u32, u32>,
    /// Each component-owned resource lifted into `root.resources` (LLP
    /// 1191 S4b), with the use that owns it.
    pub owned: Vec<OwnedRow>,
    /// Each component-owned resource and mutation, by its root name: the
    /// region arm its use sits in (or none) and the instance that declares it.
    pub requests: BTreeMap<String, (Owner, u32)>,
    /// The `root.states` owned by an instance outside every region that
    /// start with the root's own, before boot settlement: those a
    /// component-owned resource's arguments or gate read, which that
    /// settlement asks with.
    pub early: BTreeSet<usize>,
    /// Components left unexpanded during frontend checking (`LLP 1243.002` D4 / Wave 4).
    /// Non-empty only when closed-interface components bypass full expansion to prevent
    /// $O(2^D)$ `slot` blowup or $O(U \cdot |C|)$ frontend work.
    pub unexpanded: BTreeSet<String>,
}

/// A component-owned resource's row in the expanded root.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnedRow {
    /// Its root name (`got#3`).
    pub name: String,
    /// The component that declares it.
    pub component: String,
    /// The use that owns it.
    pub span: crate::Span,
    /// What shows that use, in the root's scope (the conjunction of the
    /// `if` arms around it); `None` outside every region.
    pub shown: Option<Expr>,
}

/// One instance expression. Source expansion keeps substitution; lowering
/// may replace its occurrences with a load of one executable row.
#[derive(Debug, Clone, PartialEq)]
pub struct Thunk {
    /// A name outside the authored namespace.
    pub name: String,
    /// The resolved expression in the use site's scope.
    pub expr: Expr,
    /// The instance frame in which the expression is evaluated.
    pub owner: Owner,
    /// The declaring component use in the source map.
    pub instance: u32,
    /// The declaration or argument's source span.
    pub span: crate::Span,
}

/// What owns a slot of the expanded root, and so when its initializer runs.
/// A child's state lives exactly as long as its instance: it is created,
/// its initializer evaluated in the use site's scope, when the instance is
/// (after settlement, so it may read derives, resources, a `match` binding
/// or a row's item), and dropped with it. It runs once per instance; a
/// later change to what it read does not run it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// The root's own `state`: initialized at boot, before settlement.
    Root,
    /// A child used outside every region: a root slot, initialized when
    /// the root instance first renders, after boot settlement.
    Instance,
    /// A child used inside a region: arm `arm` of the region tagged `tag`
    /// (a `for` row is arm 0; an `if`'s then/else and a `match`'s
    /// some/none are arms 0 and 1) owns it, one value per arm instance.
    Arm {
        /// The innermost enclosing region's tag.
        tag: u32,
        /// Which of its arms.
        arm: u8,
    },
}

/// One component instantiation the inliner expanded (LLP 1035.005 D3):
/// which component, which instantiation's view holds the use, and where the
/// use is written there. The development map walks `parent` to render a
/// node's chain (`Bubble ← Messages app.contract:459`); refusal diagnostics
/// also trace supplied actions through it. None of it reaches the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    /// The component instantiated.
    pub component: String,
    /// The instance whose view holds the use; `None` for the root.
    pub parent: Option<u32>,
    /// The call in the parent's view, when caller locations are requested.
    pub span: Option<crate::Span>,
}

impl Expanded {
    /// Each expanded action name and the instance that declared it, including the root.
    pub fn component_actions(&self) -> impl Iterator<Item = (&Instance, &str)> {
        self.root
            .actions
            .iter()
            .zip(&self.action_instances)
            .map(|(action, &instance)| (&self.instances[instance as usize], action.name.as_str()))
    }
}

/// Expand the file's root: inline every use and lift every child's own
/// declarations into it, every action call expanded (LLP 1089).
pub fn expand(file: &File) -> Result<Expanded, SyntaxError> {
    first(expand_all(file, false))
}

/// Expand with development source provenance for the mapped compiler entry.
pub fn expand_mapped(file: &File) -> Result<Expanded, SyntaxError> {
    first(expand_all(file, true))
}

fn first((expanded, mut errors): (Expanded, Vec<SyntaxError>)) -> Result<Expanded, SyntaxError> {
    if errors.is_empty() {
        Ok(expanded)
    } else {
        Err(errors.swap_remove(0))
    }
}

/// Expand a verification program with its declaration identities and no caller locations.
pub fn expand_for_verification(file: &File) -> Result<Expanded, SyntaxError> {
    first(expand_hygienic(file, false))
}

/// Expand, recording every use that cannot be expanded and going on: a use
/// of an unknown component (or one nested too deeply) is left out, and a
/// prop, provider, or derive it lacks reads as `?`, so what depends on it is
/// a consequence the checker does not repeat. The expansion is complete only
/// when no error is returned; a file without a component returns an empty
/// expansion and a refusal. Instance ownership is preserved for lowering.
pub fn expand_all(file: &File, _mapped: bool) -> (Expanded, Vec<SyntaxError>) {
    expand_hygienic(file, true)
}

fn expand_hygienic(file: &File, capture_callers: bool) -> (Expanded, Vec<SyntaxError>) {
    let (mut expanded, errors) = expand_with_sites(file, capture_callers, false, None);
    hygiene(&mut expanded, file);
    (expanded, errors)
}

/// [`expand_all`] before [`hygiene`]: what the type pass checks, so a
/// caller's own names are still the author's when a `let` is refused.
pub fn expand_checked(file: &File, _mapped: bool) -> (Expanded, Vec<SyntaxError>) {
    expand_with_sites(file, true, false, None)
}

/// [`expand_checked`] keeping closed-interface components in `unexpanded` uninlined so
/// frontend checking never pays $O(2^D)$ `slot` blowup or $O(U \cdot |C|)$ expansion cost
/// (`LLP 1243.002` D4 / Wave 4).
pub fn expand_checked_selective(
    file: &File,
    capture_callers: bool,
    unexpanded: &BTreeSet<String>,
) -> (Expanded, Vec<SyntaxError>) {
    if unexpanded.is_empty() {
        return expand_with_sites(file, capture_callers, false, None);
    }
    let (mut expanded, errors) = expand_with_sites(file, capture_callers, false, Some(unexpanded));
    expanded.unexpanded = unexpanded.clone();
    (expanded, errors)
}

/// Expand with ownership identities but without retaining component caller spans.
pub fn expand_checked_for_verification(file: &File) -> (Expanded, Vec<SyntaxError>) {
    expand_with_sites(file, false, false, None)
}

/// [`expand_all`] with every typed prop's and inject's argument ascribed
/// its declared type ([`Expr::Typed`]), so the expansion alone says what
/// each use was checked against: what `contract lean` embeds, for the
/// semantics' checker to judge. The plan compiler expands without it.
/// Its calls are renamed apart as the plan's are ([`hygiene`]).
pub fn expand_typed(file: &File) -> (Expanded, Vec<SyntaxError>) {
    let (mut expanded, errors) = expand_with_sites(file, true, true, None);
    hygiene(&mut expanded, file);
    (expanded, errors)
}

/// Expand everything except uses of components in `compiled`, keeping those
/// uses intact for compiled-once lowering while returning call-expanded,
/// hygiene-renamed child components alongside the selectively expanded root.
pub fn expand_selective(
    file: &File,
    compiled: &BTreeSet<String>,
    capture_callers: bool,
) -> (Expanded, Vec<Component>, Vec<SyntaxError>) {
    expand_selective_sites(file, compiled, None, capture_callers)
}

/// Like [`expand_selective`], optionally restricting retained `Node::Use` sites
/// by `(component_name, use_span)`: a use whose `(name, span)` is not in `sites`
/// is expanded inline while the remaining sites stay compiled once (`LLP 1243.002` D4).
pub fn expand_selective_sites(
    file: &File,
    compiled: &BTreeSet<String>,
    sites: Option<&BTreeSet<(String, crate::Span)>>,
    capture_callers: bool,
) -> (Expanded, Vec<Component>, Vec<SyntaxError>) {
    let (called, called_errors) = calls::expand_file(file);
    let mut called = called.into_owned();
    let (body_instances, body_errors) =
        vnext::inline_non_compiled_body_uses(&mut called, compiled, sites, capture_callers);
    let records = record_constructors(&called);
    let declarations: BTreeMap<_, _> = file
        .components
        .iter()
        .skip(1)
        .filter(|c| compiled.contains(&c.name))
        .map(|c| (c.name.as_str(), c))
        .collect();
    for c in called.components.iter_mut().skip(1) {
        if compiled.contains(&c.name) {
            calls::hygiene(&mut c.actions, &records);
            ascribe_use_args(&mut c.view, file, &declarations);
        }
    }
    let (mut expanded, mut errors) =
        expand_prepared(&called, capture_callers, false, Some(compiled), sites);
    expanded.body_instances = body_instances;
    ascribe_use_args(&mut expanded.root.view, file, &declarations);
    calls::hygiene(&mut expanded.root.actions, &records);
    let mut all = called_errors;
    all.extend(body_errors);
    all.append(&mut errors);
    (expanded, called.components, all)
}

fn ascribe_use_args(nodes: &mut [Node], file: &File, declarations: &BTreeMap<&str, &Component>) {
    let mut stack: Vec<&mut Node> = nodes.iter_mut().collect();
    while let Some(node) = stack.pop() {
        if let Node::Use { name, args, .. } = node {
            if let Some(c) = declarations.get(name.as_str()) {
                use_node::fill_prop_defaults(file, c, args);
                for arg in args {
                    let prop = c.props.iter().find(|p| p.name == arg.name);
                    let Some(ty) = prop.and_then(|p| p.ty.as_ref()) else {
                        continue;
                    };
                    if !is_action(ty)
                        && !matches!(arg.value, Expr::Typed(..))
                        && (untyped_leaf(&arg.value) || ty.contains_enum())
                    {
                        let span = arg.value.span();
                        let v = std::mem::replace(&mut arg.value, Expr::None(span));
                        arg.value = Expr::Typed(Box::new(v), ty.clone(), span);
                    }
                }
            }
        }
        for kids in node.child_lists_mut() {
            stack.extend(kids.iter_mut());
        }
    }
}

/// Rename apart the parameters and binders of every action that calls
/// another ([`calls::hygiene`]): the last step of [`expand_all`].
pub fn hygiene(expanded: &mut Expanded, file: &File) {
    calls::hygiene(&mut expanded.root.actions, &record_constructors(file));
}

/// The file's record constructors: every declared shape that is not also a
/// `fn`. A call naming one builds that record ahead of any name in scope
/// (LLP 1035.005.000 D3), so expansion never replaces such a call's head.
fn record_constructors(file: &File) -> BTreeSet<String> {
    file.shapes
        .iter()
        .map(|shape| &shape.name)
        .filter(|name| !file.fns.iter().any(|f| &f.name == *name))
        .cloned()
        .collect()
}

/// Whether `e` holds a `none` or a `[]` outside an [`Expr::Typed`]: a leaf
/// whose element type only a declaration can say.
fn untyped_leaf(e: &Expr) -> bool {
    match e {
        Expr::None(_) => true,
        Expr::List(items, _) if items.is_empty() => true,
        Expr::Typed(..) | Expr::Arrow { .. } => false,
        _ => e.operands().any(untyped_leaf),
    }
}

/// `action`: a prop that names an action, never a value.
pub(crate) fn is_action(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Action(..)) || matches!(ty, TypeExpr::Named(name, _) if name == "action")
}

/// The stand-in for a value a refused use could not supply.
fn absent(span: crate::Span) -> Expr {
    Expr::Ident("?".into(), span)
}

fn expand_with_sites(
    file: &File,
    capture_callers: bool,
    typed_props: bool,
    compiled: Option<&BTreeSet<String>>,
) -> (Expanded, Vec<SyntaxError>) {
    // Same-component calls first, each in its own component's scope (LLP
    // 1089 D7): lifting then substitutes caller and callee alike.
    let (called, mut called_errors) = calls::expand_file(file);
    let (expanded, mut errors) =
        expand_prepared(&called, capture_callers, typed_props, compiled, None);
    called_errors.append(&mut errors);
    (expanded, called_errors)
}

fn expand_prepared(
    file: &File,
    capture_callers: bool,
    typed_props: bool,
    compiled: Option<&BTreeSet<String>>,
    compiled_sites: Option<&BTreeSet<(String, crate::Span)>>,
) -> (Expanded, Vec<SyntaxError>) {
    let Some(source) = file.components.first() else {
        return (
            Expanded::default(),
            vec![SyntaxError {
                id: "analyze-no-component",
                message: "a file needs a component".into(),
                span: crate::Span::point(1, 1),
            }],
        );
    };
    // Expansion replaces the view; retain only the root declarations here.
    let mut root = Component {
        name: source.name.clone(),
        props: source.props.clone(),
        injects: source.injects.clone(),
        provides: source.provides.clone(),
        slot: source.slot,
        states: source.states.clone(),
        persist: source.persist.clone(),
        derives: source.derives.clone(),
        resources: source.resources.clone(),
        mutations: source.mutations.clone(),
        actions: source.actions.clone(),
        tasks: source.tasks.clone(),
        sequences: source.sequences.clone(),
        tools: source.tools.clone(),
        requires: source.requires.clone(),
        properties: source.properties.clone(),
        view: Vec::new(),
        params: source.params.clone(),
        anatomy: source.anatomy.clone(),
        members: Default::default(),
        span: source.span,
    };
    // A child's device facts are the root's resources, one a component.
    for c in file.components.iter().skip(1) {
        for r in c.resources.iter().filter(|r| reads_device(r)) {
            root.resources.push(ResourceDecl {
                name: hoisted(&c.name, &r.name),
                ..r.clone()
            });
        }
    }
    // @ref LLP 1038 D3 — a compiler slot, before authored initializers and
    // before the per-use states are lifted. `none` is only an AST placeholder;
    // types supplies Router and lowering leaves its initialization to launch.
    if let Some(routes) = &file.routes {
        root.states.insert(
            0,
            Binding {
                name: routes.slot.clone(),
                expr: Expr::None(routes.span),
                span: routes.span,
            },
        );
        if routes::has_settled_route_guards(file) {
            root.states.insert(
                1,
                Binding {
                    name: routes::ROUTE_HOLD_SLOT.into(),
                    expr: Expr::Bool(false, routes.span),
                    span: routes.span,
                },
            );
        }
    }
    let mut counter = 0u32;
    let records = record_constructors(file);
    let discarded_slots = use_node::discarded_slots(file);
    let mut component_index: HashMap<&str, usize> = HashMap::with_capacity(file.components.len());
    for (idx, c) in file.components.iter().enumerate() {
        component_index.entry(c.name.as_str()).or_insert(idx);
    }
    let mut ctx = Ctx {
        file,
        clock_readers: std::cell::OnceCell::new(),
        component_index,
        resolved_derives_cache: HashMap::new(),
        records: &records,
        discarded_slots: &discarded_slots,
        counter: &mut counter,
        depth: 0,
        path: file
            .components
            .first()
            .map(|c| c.name.clone())
            .into_iter()
            .collect(),
        site_depth: 0,
        provides: Vec::new(),
        fill: None,
        arms: Vec::new(),
        gates: Vec::new(),
        binders: Vec::new(),
        first_root: true,
        declared_router: routes::declared_router(file).map(|r| r.slot.as_str()),
        tabs: false,
        next_tag: 1,
        region_instances: BTreeMap::new(),
        thunks: Vec::new(),
        extra_states: Vec::new(),
        extra_actions: Vec::new(),
        curried_args: BTreeMap::new(),
        sibling_captures: BTreeMap::new(),
        extra_resources: Vec::new(),
        extra_mutations: Vec::new(),
        owned: Vec::new(),
        requests: BTreeMap::new(),
        route_entry: None,
        instance: 0,
        capture_callers,
        typed_props,
        compiled,
        compiled_sites,
        errors: Vec::new(),
        missing_injects: HashMap::new(),
        instances: vec![Instance {
            component: file.components[0].name.clone(),
            parent: None,
            span: None,
        }],
    };
    let none = BTreeMap::new();
    let mut subst = Subst::new(&none, &records);
    for b in &source.provides {
        ctx.provides
            .push((b.name.clone(), subst_expr(&b.expr, &mut subst)));
    }
    // Expand declarative `outlet` before implicit_notfound so `notfound` wraps it.
    let outlet_view = routes::expand_outlets(file, &source.view);
    let view_after_outlet = outlet_view.as_deref().unwrap_or(&source.view);
    // @ref LLP 1116.009 D2 — an app with no `notfound` route is given one, and
    // its screen where the app draws a route per stack entry.
    let screen = implicit_notfound(file)
        .then(|| {
            let routes = file.routes.as_ref()?;
            implicit_notfound_view(routes, view_after_outlet)
        })
        .flatten();
    let written;
    let source_view = match screen {
        Some(view) => {
            written = view;
            &written
        }
        None => view_after_outlet,
    };
    let renamed = rename_nodes(source_view, &BTreeMap::new(), 0, &discarded_slots);
    let view = inline_nodes(&renamed, &mut subst, &mut ctx).unwrap_or_default();
    root.view = view;
    let mut owners = vec![Owner::Root; root.states.len()];
    let mut state_instances = vec![0; root.states.len()];
    for (b, owner, instance) in ctx.extra_states {
        root.states.push(b);
        owners.push(owner);
        state_instances.push(instance);
    }
    let mut action_instances = vec![0; root.actions.len()];
    for (a, instance) in ctx.extra_actions {
        root.actions.push(a);
        action_instances.push(instance);
    }
    root.resources.extend(ctx.extra_resources);
    root.mutations.extend(ctx.extra_mutations);
    calls::resolve(
        &mut root.actions,
        &records,
        file,
        &mut ctx.curried_args,
        &mut ctx.errors,
    );
    let early = owned::early_states(&root, &owners, &ctx.owned, &mut ctx.errors);
    let errors = ctx.errors;
    let expanded = Expanded {
        root,
        thunks: ctx.thunks,
        owners,
        instances: ctx.instances,
        body_instances: BTreeMap::new(),
        region_instances: ctx.region_instances,
        state_instances,
        action_instances,
        curried_args: ctx.curried_args,
        sibling_captures: ctx.sibling_captures,
        owned: ctx.owned,
        requests: ctx.requests,
        early,
        unexpanded: BTreeSet::new(),
    };
    (expanded, errors)
}

/// What inlining carries down the tree besides the substitution.
struct Ctx<'a> {
    clock_readers: std::cell::OnceCell<BTreeSet<use_node::Reader<'a>>>,
    file: &'a File,
    /// First-declared component index by name for O(1) lookups during inlining.
    component_index: HashMap<&'a str, usize>,
    /// Per-component cached resolved derives so repeated uses don't re-resolve them.
    resolved_derives_cache: HashMap<&'a str, Rc<Vec<(&'a Binding, Expr)>>>,
    /// The file's record constructors (`record_constructors`).
    records: &'a BTreeSet<String>,
    /// Slot components whose views cannot reach their supplied fill.
    discarded_slots: &'a BTreeSet<String>,
    counter: &'a mut u32,
    depth: u32,
    /// The components whose views are being inlined, outermost first: a use
    /// of one of them is recursion, which never terminates.
    path: Vec<String>,
    /// Emitted view/region sites above the node being expanded. A component
    /// use and a slot's `children` are replaced, so neither consumes a site.
    site_depth: usize,
    /// Provided bindings in force, outermost component first, each already
    /// substituted into the scope of the component that provides it.
    provides: Vec<(String, Expr)>,
    /// What fills `children` here: `Some` inside a slot view that can render
    /// the supplied nodes, `None` elsewhere.
    fill: Option<Rc<Fill>>,
    /// The region arms enclosing the current site, outermost first.
    arms: Vec<Owner>,
    /// Beside `arms`, what shows each arm, read in the root's scope: an
    /// `if`'s condition or its negation, or a view `match` arm's pattern
    /// ([`vnext::inline_match_arms`]). `None` for a row, an optional `match`
    /// arm or a tab panel, whose showing no root expression states.
    gates: Vec<Option<Expr>>,
    /// The names the enclosing view `match` arms bind.
    binders: Vec<String>,
    /// The first emitted element or region consumes the app's root position.
    first_root: bool,
    declared_router: Option<&'a str>,
    /// Whether the current site lies between a navigation root and its
    /// routes, where a `tabpanel` is a tab built when first selected.
    tabs: bool,
    /// The next region tag.
    next_tag: u32,
    region_instances: BTreeMap<u32, u32>,
    /// The children's `state`s lifted into the root, with their owners and
    /// the instance that declared them.
    extra_states: Vec<(Binding, Owner, u32)>,
    thunks: Vec<Thunk>,
    /// The children's `action`s lifted into the root, with their instance.
    extra_actions: Vec<(Action, u32)>,
    curried_args: BTreeMap<String, (Expr, Owner)>,
    sibling_captures: BTreeMap<String, Expr>,
    /// Visit-keyed route-component `resource`s, and the component-owned
    /// ones (`owned`), lifted into the root.
    extra_resources: Vec<ResourceDecl>,
    /// Component-owned `mutation`s lifted into the root (`owned`).
    extra_mutations: Vec<MutationDecl>,
    /// The component-owned resources among `extra_resources`.
    owned: Vec<OwnedRow>,
    /// `Expanded::requests`.
    requests: BTreeMap<String, (Owner, u32)>,
    route_entry: Option<RouteVisit>,
    /// The instantiation whose view is being inlined: 0 at the root.
    instance: u32,
    capture_callers: bool,
    /// Ascribe every typed prop's and inject's argument (`expand_typed`).
    typed_props: bool,
    /// Components kept as `Node::Use` for compiled-once lowering.
    compiled: Option<&'a BTreeSet<String>>,
    /// Optional per-use-site filter for compiled-once retention (`(name, span)`).
    compiled_sites: Option<&'a BTreeSet<(String, crate::Span)>>,
    /// Every instantiation so far, the root first (LLP 1035.005 D3).
    instances: Vec<Instance>,
    /// A shared call site can lack different providers on different visits.
    /// Keep the first error's position and the union of missing declaration indices.
    missing_injects: HashMap<(crate::Span, &'a str), (usize, BTreeSet<usize>)>,
    /// Uses that could not be expanded, in the order met.
    errors: Vec<SyntaxError>,
}

/// The outlet arm and the component that contains it. A subsection at the
/// same region depth mounts once for the whole life of each matching visit.
struct RouteVisit {
    route: String,
    entry: String,
    parent_instance: u32,
    depth: usize,
}

/// A `slot` component's fill: the nodes indented under its use, with what
/// they are inlined against there — the use site's substitution, providers,
/// own fill and instance. It is inlined at each `children` node it reaches,
/// under the region arms around that node, so a fill shown twice, or once
/// per row, is a separate instance each time, and a stateful child in it is
/// owned by the arm around `children`, not the arm around the use.
struct Fill {
    nodes: Vec<Node>,
    named: BTreeMap<String, Vec<Node>>,
    subst: BTreeMap<String, Expr>,
    value_only: BTreeSet<String>,
    /// The caller's providers remain below the callee's on the stack.
    provider_depth: usize,
    outer: Option<Rc<Fill>>,
    instance: u32,
    /// The use site's component path: a use in the fill is that site's.
    path: Vec<String>,
}

impl Ctx<'_> {
    fn retained(&self, name: &str, span: crate::Span) -> bool {
        self.compiled.is_some_and(|set| set.contains(name))
            && self
                .compiled_sites
                .is_none_or(|sites| sites.contains(&(name.to_owned(), span)))
    }

    // A framed child owns its state. An inlined child needs the arms around
    // `children` on the stack when we lift its state (LLP 1017 P4c).
    fn lifts_state(&self, children: &[Node]) -> bool {
        if children.is_empty() {
            return false;
        }
        let mut pending = vec![children];
        let mut seen = BTreeSet::new();
        while let Some(nodes) = pending.pop() {
            for node in Node::walk(nodes) {
                match node {
                    Node::Use { name, span, .. } if !self.retained(name, *span) => {
                        let Some(&index) = self.component_index.get(name.as_str()) else {
                            continue;
                        };
                        if seen.insert(index) {
                            let c = &self.file.components[index];
                            if !c.states.is_empty() {
                                return true;
                            }
                            pending.push(&c.view);
                        }
                    }
                    Node::Children { .. } | Node::Slot { .. } if self.fill.is_some() => {
                        return true
                    }
                    _ => {}
                }
            }
        }
        false
    }

    /// A fresh region tag.
    fn tag(&mut self) -> u32 {
        self.first_root = false;
        let tag = self.next_tag;
        self.region_instances.insert(tag, self.instance);
        self.next_tag += 1;
        tag
    }

    /// Inline under arm `arm` of the region tagged `tag`, which `gate`
    /// shows: what a child used there declares, that arm's instance owns.
    fn in_arm<T>(
        &mut self,
        tag: u32,
        arm: u8,
        gate: Option<Expr>,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.arms.push(Owner::Arm { tag, arm });
        self.gates.push(gate);
        let out = f(self);
        self.gates.pop();
        self.arms.pop();
        out
    }

    fn push_arm(&mut self, tag: u32, arm: u8, gate: Option<Expr>) {
        self.arms.push(Owner::Arm { tag, arm });
        self.gates.push(gate);
    }

    fn pop_arm(&mut self) {
        self.gates.pop();
        self.arms.pop();
    }

    fn refuse(&mut self, id: &'static str, message: impl Into<String>, span: crate::Span) {
        // A fill inlined at two `children` nodes meets its errors twice.
        if self.errors.iter().any(|e| e.id == id && e.span == span) {
            return;
        }
        self.errors.push(SyntaxError {
            id,
            message: message.into(),
            span,
        });
    }
}

/// Inline a default `children` or named `@slot` fill in its own stack frame so
/// `inline_nodes` stays well within the 2 MiB debug stack budget.
#[inline(never)]
fn inline_fill(
    slot_name: Option<&str>,
    span: crate::Span,
    ctx: &mut Ctx<'_>,
    out: &mut Vec<Node>,
) -> Result<(), SyntaxError> {
    let Some(fill) = ctx.fill.clone() else {
        let msg = match slot_name {
            None => "`children` belongs in a component that declares `slot`".to_string(),
            Some(name) => format!("`@{name}` belongs in a component that declares `slot {name}`"),
        };
        ctx.refuse("syntax-children-without-slot", msg, span);
        return Ok(());
    };
    let Some(nodes) = slot_name.map_or(Some(&fill.nodes), |name| fill.named.get(name)) else {
        return Ok(());
    };
    let hidden = ctx.provides.split_off(fill.provider_depth);
    let outer_fill = std::mem::replace(&mut ctx.fill, fill.outer.clone());
    let outer_instance = std::mem::replace(&mut ctx.instance, fill.instance);
    let outer_path = std::mem::replace(&mut ctx.path, fill.path.clone());
    let mut site = Subst::new(&fill.subst, ctx.records).with_value_only(&fill.value_only);
    let body = inline_nodes(nodes, &mut site, ctx);
    ctx.provides.extend(hidden);
    ctx.fill = outer_fill;
    ctx.instance = outer_instance;
    ctx.path = outer_path;
    out.extend(body?);
    Ok(())
}

#[inline(never)]
fn inline_when(
    cond: &Expr,
    then: &[Node],
    otherwise: &[Node],
    span: crate::Span,
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'_>,
    out: &mut Vec<Node>,
) -> Result<(), SyntaxError> {
    let tag = ctx.tag();
    let prev_route = routes::route_arm_match(cond).map(|(route, entry)| {
        ctx.route_entry.replace(RouteVisit {
            route,
            entry,
            parent_instance: ctx.instance,
            depth: ctx.gates.len() + 1,
        })
    });
    let cond = subst_expr(cond, subst);
    let negated = Expr::Unary(crate::ast::UnOp::Not, Box::new(cond.clone()), span);
    ctx.push_arm(tag, 0, Some(cond.clone()));
    let then = inline_nodes(then, subst, ctx);
    ctx.pop_arm();
    if let Some(prev) = prev_route {
        ctx.route_entry = prev;
    }
    ctx.push_arm(tag, 1, Some(negated));
    let otherwise = inline_nodes(otherwise, subst, ctx);
    ctx.pop_arm();
    out.push(Node::When {
        tag,
        cond,
        then: then?,
        otherwise: otherwise?,
        span,
    });
    Ok(())
}

#[inline(never)]
fn inline_each(
    var: &str,
    index: Option<&String>,
    list: &Expr,
    key: &Expr,
    body: &[Node],
    span: crate::Span,
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'_>,
    out: &mut Vec<Node>,
) -> Result<(), SyntaxError> {
    let tag = ctx.tag();
    let list = subst_expr(list, subst);
    let tabs = ctx.tabs;
    if ctx
        .declared_router
        .is_some_and(|slot| routes::is_stack_list(&list, slot))
    {
        ctx.tabs = false;
    }
    let body = ctx.in_arm(tag, 0, None, |ctx| inline_nodes(body, subst, ctx));
    ctx.tabs = tabs;
    out.push(Node::Each {
        tag,
        var: var.to_string(),
        index: index.cloned(),
        list,
        key: subst_expr(key, subst),
        body: body?,
        span,
    });
    Ok(())
}

#[inline(never)]
fn inline_match(
    subject: &Expr,
    some: &(String, Vec<Node>),
    none: &[Node],
    span: crate::Span,
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'_>,
    out: &mut Vec<Node>,
) -> Result<(), SyntaxError> {
    let tag = ctx.tag();
    let body = ctx.in_arm(tag, 0, None, |ctx| inline_nodes(&some.1, subst, ctx));
    let none = ctx.in_arm(tag, 1, None, |ctx| inline_nodes(none, subst, ctx));
    out.push(Node::Match {
        tag,
        subject: subst_expr(subject, subst),
        some: (some.0.clone(), body?),
        none: none?,
        span,
    });
    Ok(())
}

fn inline_nodes(
    nodes: &[Node],
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'_>,
) -> Result<Vec<Node>, SyntaxError> {
    let mut out = Vec::with_capacity(nodes.len());
    for n in nodes {
        let is_site = !matches!(
            n,
            Node::Use { .. } | Node::Children { .. } | Node::Slot { .. } | Node::Empty(_)
        );
        if is_site && ctx.site_depth >= 256 {
            ctx.refuse(
                "syntax-inline-depth",
                "inlined views nest more than 256 sites deep",
                n.span(),
            );
            continue;
        }
        ctx.site_depth += usize::from(is_site);
        let res = match n {
            Node::Use {
                name,
                args,
                children,
                span,
            } if ctx.retained(name, *span) && !ctx.lifts_state(children) => {
                vnext::inline_compiled_use(name, args, children, *span, subst, ctx, &mut out)
            }
            Node::Use { .. } => {
                out.extend(use_node::inline_use(n, subst, ctx)?);
                Ok(())
            }
            Node::Children { span } => inline_fill(None, *span, ctx, &mut out),
            Node::Slot { name, span } => inline_fill(name.as_deref(), *span, ctx, &mut out),
            Node::Empty(_) => Ok(()),
            Node::Hole(span) => {
                out.push(Node::Hole(*span));
                Ok(())
            }
            Node::Let {
                name,
                value,
                body,
                span,
            } => vnext::inline_let(name, value, body, *span, subst, ctx, &mut out),
            Node::WithStyle { attrs, body, span } => {
                vnext::inline_with_style(attrs, body, *span, subst, ctx, &mut out)
            }
            Node::Section {
                name,
                attrs,
                when,
                body,
                span,
            } => vnext::inline_section(
                name,
                attrs,
                when.as_ref(),
                body,
                *span,
                subst,
                ctx,
                &mut out,
            ),
            Node::Element {
                tag,
                positional,
                attrs,
                children,
                span,
                ..
            } => vnext::inline_element(
                tag, positional, attrs, children, *span, subst, ctx, &mut out,
            ),
            Node::When {
                cond,
                then,
                otherwise,
                span,
                ..
            } => inline_when(cond, then, otherwise, *span, subst, ctx, &mut out),
            Node::Each {
                var,
                index,
                list,
                key,
                body,
                span,
                ..
            } => inline_each(
                var,
                index.as_ref(),
                list,
                key,
                body,
                *span,
                subst,
                ctx,
                &mut out,
            ),
            Node::Match {
                subject,
                some,
                none,
                span,
                ..
            } => inline_match(subject, some, none, *span, subst, ctx, &mut out),
            Node::MatchArms {
                subject,
                outcome,
                arms,
                span,
                ..
            } => vnext::inline_match_arms(
                subject,
                outcome.as_deref(),
                arms,
                *span,
                subst,
                ctx,
                &mut out,
            ),
        };
        ctx.site_depth -= usize::from(is_site);
        res?;
    }
    Ok(out)
}

// View binders must differ from lifted declarations as well as parent names:
// a substituted derive or provider still reads its component's scope.
// Borrow renamed strings directly; subst_expr retains each reference's span.
fn rename_nodes(
    nodes: &[Node],
    map: &BTreeMap<String, String>,
    n: u32,
    discarded_slots: &BTreeSet<String>,
) -> Vec<Node> {
    let binder = |name: &str| format!("{name}#view{n}");
    nodes
        .iter()
        .map(|node| match node {
            Node::Element {
                tag,
                positional,
                attrs,
                children,
                span,
                instance,
            } => Node::Element {
                tag: tag.clone(),
                positional: positional
                    .iter()
                    .map(|e| map_positional(tag, e, |e| renamed_locals(e, map)))
                    .collect(),
                attrs: attrs
                    .iter()
                    .map(|a| Attr {
                        name: a.name.clone(),
                        value: map_attr_value(a, |e| renamed_locals(e, map)),
                        span: a.span,
                        written: a.written,
                    })
                    .collect(),
                children: rename_nodes(children, map, n, discarded_slots),
                span: *span,
                instance: *instance,
            },
            Node::Use {
                name,
                args,
                children,
                span,
            } => Node::Use {
                name: name.clone(),
                args: args
                    .iter()
                    .map(|a| Attr {
                        name: a.name.clone(),
                        value: renamed_locals(&a.value, map),
                        span: a.span,
                        written: a.written,
                    })
                    .collect(),
                // A fill no one renders is not copied; one placeholder keeps the
                // span `syntax-no-slot` names for a slotless component.
                children: if discarded_slots.contains(name) {
                    children
                        .first()
                        .map(|c| Node::Children { span: c.span() })
                        .into_iter()
                        .collect()
                } else {
                    rename_nodes(children, map, n, discarded_slots)
                },
                span: *span,
            },
            Node::Children { span } => Node::Children { span: *span },
            Node::When {
                tag,
                cond,
                then,
                otherwise,
                span,
            } => Node::When {
                tag: *tag,
                cond: renamed_locals(cond, map),
                then: rename_nodes(then, map, n, discarded_slots),
                otherwise: rename_nodes(otherwise, map, n, discarded_slots),
                span: *span,
            },
            Node::Each {
                tag,
                var,
                index,
                list,
                key,
                body,
                span,
            } => {
                let mut inner = map.clone();
                let fresh = binder(var);
                inner.insert(var.clone(), fresh.clone());
                let index = index.as_ref().map(|i| {
                    let fresh = binder(i);
                    inner.insert(i.clone(), fresh.clone());
                    fresh
                });
                Node::Each {
                    tag: *tag,
                    var: fresh,
                    index,
                    list: renamed_locals(list, map),
                    key: renamed_locals(key, &inner),
                    body: rename_nodes(body, &inner, n, discarded_slots),
                    span: *span,
                }
            }
            Node::Match {
                tag,
                subject,
                some,
                none,
                span,
            } => {
                let mut inner = map.clone();
                let fresh = binder(&some.0);
                inner.insert(some.0.clone(), fresh.clone());
                Node::Match {
                    tag: *tag,
                    subject: renamed_locals(subject, map),
                    some: (fresh, rename_nodes(&some.1, &inner, n, discarded_slots)),
                    none: rename_nodes(none, map, n, discarded_slots),
                    span: *span,
                }
            }
            Node::MatchArms {
                tag,
                subject,
                outcome,
                arms,
                span,
            } => vnext::rename_match_arms(
                *tag,
                subject,
                outcome.as_deref(),
                arms,
                *span,
                map,
                n,
                discarded_slots,
            ),
            Node::Empty(span) => Node::Empty(*span),
            Node::Hole(span) => Node::Hole(*span),
            Node::Slot { name, span } => Node::Slot {
                name: name.clone(),
                span: *span,
            },
            Node::Let {
                name,
                value,
                body,
                span,
            } => vnext::rename_let(name, value, body, *span, map, n, discarded_slots),
            Node::WithStyle { attrs, body, span } => {
                vnext::rename_with_style(attrs, body, *span, map, n, discarded_slots)
            }
            Node::Section {
                name,
                attrs,
                when,
                body,
                span,
            } => vnext::rename_section(
                name,
                attrs,
                when.as_ref(),
                body,
                *span,
                map,
                n,
                discarded_slots,
            ),
        })
        .collect()
}

// Class names, surface names and transfer constructors are syntax. Share only their values.
enum AttrValue<'a> {
    ClassChoice(&'a Expr, &'a Expr, &'a Expr, crate::Span),
    AttributeCall(&'a str, &'a [Expr], crate::Span),
    Syntax,
    Value(&'a Expr),
}

fn attr_value(a: &Attr) -> AttrValue<'_> {
    match (a.name.as_str(), &a.value) {
        ("class", Expr::Ternary(cond, yes, no, span)) => {
            AttrValue::ClassChoice(cond, yes, no, *span)
        }
        ("surface" | "dataTransfer", Expr::Call(name, args, span)) => {
            AttrValue::AttributeCall(name, args, *span)
        }
        ("class" | "surface", _) => AttrValue::Syntax,
        (_, e) => AttrValue::Value(e),
    }
}

/// Expressions read by an attribute, excluding syntax such as class names.
pub fn attribute_values(a: &Attr) -> &[Expr] {
    match attr_value(a) {
        AttrValue::ClassChoice(value, ..) | AttrValue::Value(value) => std::slice::from_ref(value),
        AttrValue::AttributeCall(_, args, _) => args,
        AttrValue::Syntax => &[],
    }
}

fn map_attr_value(a: &Attr, mut f: impl FnMut(&Expr) -> Expr) -> Expr {
    match attr_value(a) {
        AttrValue::ClassChoice(cond, yes, no, span) => Expr::Ternary(
            Box::new(f(cond)),
            Box::new(yes.clone()),
            Box::new(no.clone()),
            span,
        ),
        AttrValue::AttributeCall(name, args, span) => {
            let fields = args.iter().map(|arg| match arg {
                Expr::NamedArg(key, value, at) if a.name == "dataTransfer" => {
                    Expr::NamedArg(key.clone(), Box::new(f(value)), *at)
                }
                _ => f(arg),
            });
            Expr::Call(name.into(), fields.collect(), span)
        }
        AttrValue::Syntax => a.value.clone(),
        AttrValue::Value(e) => f(e),
    }
}

fn map_positional(tag: &str, e: &Expr, f: impl FnOnce(&Expr) -> Expr) -> Expr {
    if crate::ast::is_input_switch(tag, e)
        || crate::ast::is_input_multiple(tag, e)
        || crate::ast::is_scroll_document(tag, e)
    {
        e.clone()
    } else {
        f(e)
    }
}

/// Whether a statement of `body`, in a called action's too, is `name(…)`.
pub fn commands(body: &[Stmt], name: &str) -> bool {
    body.iter().any(|s| match s {
        Stmt::Command { name: n, .. } => n == name,
        Stmt::If {
            then, otherwise, ..
        } => commands(then, name) || commands(otherwise, name),
        Stmt::Match { some, none, .. } => commands(&some.1, name) || commands(none, name),
        Stmt::MatchArms { arms, .. } => arms.iter().any(|arm| commands(&arm.body, name)),
        Stmt::Call { body, .. } => commands(body, name),
        _ => false,
    })
}

/// Pass each lifted callee's captures before its authored arguments and
/// bind them in the same order in its expanded body (LLP 1089 D9).
fn bind_captures(body: &mut [Stmt], captures: &BTreeMap<&str, Vec<&Param>>) {
    for stmt in body {
        match stmt {
            Stmt::If {
                then, otherwise, ..
            } => {
                bind_captures(then, captures);
                bind_captures(otherwise, captures);
            }
            Stmt::Match { some, none, .. } => {
                bind_captures(&mut some.1, captures);
                bind_captures(none, captures);
            }
            Stmt::MatchArms { arms, .. } => {
                for arm in arms {
                    bind_captures(&mut arm.body, captures);
                }
            }
            Stmt::Call {
                action,
                args,
                body,
                span,
                ..
            } => {
                bind_captures(body, captures);
                if let Some(own) = captures.get(action.as_str()) {
                    let ident = |p: &&Param| Expr::Ident(p.name.clone(), p.span);
                    args.splice(..0, own.iter().map(ident));
                    body.splice(
                        ..0,
                        own.iter().map(|p| Stmt::Let {
                            name: p.name.clone(),
                            expr: ident(p),
                            span: *span,
                        }),
                    );
                }
            }
            _ => {}
        }
    }
}

/// A lifted body whose calls of an action prop or injected action, at
/// every position, are marked with the action it named, its curried
/// arguments first, for [`calls::resolve`].
fn call_marked(
    body: Vec<Stmt>,
    called: &BTreeMap<String, (String, Vec<Expr>, crate::Span)>,
) -> Vec<Stmt> {
    if called.is_empty() {
        return body;
    }
    body.into_iter()
        .map(|s| match s {
            Stmt::Command { name, args, span } => match called.get(name.as_str()) {
                Some((target, held, binding)) => {
                    let authored = args.len();
                    let mut all = held.clone();
                    all.extend(args);
                    Stmt::Call {
                        action: format!("{}{target}", calls::MARK),
                        args: all,
                        body: Vec::new(),
                        authored,
                        curried: 0,
                        binding: Some(*binding),
                        span,
                    }
                }
                None => Stmt::Command { name, args, span },
            },
            Stmt::If {
                cond,
                then,
                otherwise,
                span,
            } => Stmt::If {
                cond,
                then: call_marked(then, called),
                otherwise: call_marked(otherwise, called),
                span,
            },
            Stmt::Match {
                subject,
                some,
                none,
                span,
            } => Stmt::Match {
                subject,
                some: (some.0, call_marked(some.1, called)),
                none: call_marked(none, called),
                span,
            },
            Stmt::MatchArms {
                subject,
                outcome,
                arms,
                span,
            } => Stmt::MatchArms {
                subject,
                outcome,
                arms: arms
                    .into_iter()
                    .map(|arm| StmtMatchArm {
                        pattern: arm.pattern,
                        body: call_marked(arm.body, called),
                        span: arm.span,
                    })
                    .collect(),
                span,
            },
            Stmt::Call {
                action,
                args,
                body,
                authored,
                curried,
                binding,
                span,
            } => Stmt::Call {
                action,
                args,
                body: call_marked(body, called),
                authored,
                curried,
                binding,
                span,
            },
            other => other,
        })
        .collect()
}
