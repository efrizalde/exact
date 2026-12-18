//! Closed-type inference for Contract.
//!
//! @ref LLP 1004 D3 (closed inferred types; `Option`-only absence) / LLP 0508
//! §4 (research)
//!
//! Types come from initializers, shapes, props, and the stdlib roster; there
//! are no annotations on state. `none` alone has the type `option<?>`, and the
//! `?` is filled in by the first write that says what it holds; a `?` that
//! nothing fills is a rejection, never a guess. Every rejection carries a
//! stable id and a span.
//!
//! This crate also owns [`Scope`] and [`Ref`]: how a name resolves to a slot,
//! derive, resource, prop, parameter, action, `for` item, or `match`
//! binding. Later passes resolve names through the same code, so a name means
//! one thing everywhere.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod account;
mod actions;
mod activities;
pub use activities::option_type as activity_option_type;
mod bounds;
mod calls;
mod checks;
mod closed;
mod collections;
pub use collections::collection_count_error;
mod component;
mod decorations;
mod each;
mod enums;
mod failure;
pub use failure::StatusRef;
mod frame;
mod frame_commands;
mod frames;
mod geometry;
mod held;
/// Bidirectional typed-hole inference and candidate ranking (`LLP 1223.003` D1).
pub mod holes;
mod ids;
mod injects;
mod list_maximum;
mod lists;
mod literals;
mod match_arms;
mod media;
mod mutations;
pub mod native_view;
mod owned;
mod pages;
pub use pages::page_status;
mod payload;
mod persist;
/// Router declaration checking and compile-time path expansion (LLP 1038 D2/D3).
pub mod placeholder;
mod posts;
mod properties;
pub mod records;
mod refinements;
pub mod routes;
mod selection;
mod shadows;
mod sink;
pub(crate) use sink::{err, err_dependent, err_for_type, Sink};
pub use sink::{TypeError, MAX_REFUSALS};
mod static_data;
mod surface_arguments;
use surface_arguments::SurfaceArguments;
mod tagged_enums;
mod tasks;
pub use bounds::MAX_TYPE_DEPTH;
pub use holes::HoleInfo;
pub use payload::{
    handler_accepts, handler_arity, handler_arity_message, handler_parameters, handler_payload,
    handler_signature, is_handler, HANDLERS,
};
pub use selection::event_record;
pub use url::normalize_http_origin;
/// The strings call and the tables it is checked against (LLP 1060).
pub mod strings;
/// Cross-host URL-scheme admission table (LLP 1191 D2.4).
pub mod url;
mod uses;
mod vnext;

use checks::check_shape_cycles;
use contract_syntax::{
    BinOp, Component, Expr, File, IdCarrier, Span, TemplatePart, TypeExpr, UnOp,
};
use exact_plan::Stdlib;
use frame::Frame;
use injects::check_injects;
use std::{collections::BTreeMap, sync::Arc};

/// A closed type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ty {
    /// A finite vocabulary of strings.
    Enum(Vec<String>),
    /// An opaque nominal identifier with an explicit wire carrier (`Id<T[, string|number]>`).
    Id(String, IdCarrier),
    /// A declared payload-bearing tagged enum (`enum Name`).
    TaggedEnum(String),
    /// `number`
    Number,
    /// `string`
    String,
    /// `bool`
    Bool,
    /// `unit`
    Unit,
    /// `option<T>`
    Option(Box<Ty>),
    /// `list<T>`
    List(Box<Ty>),
    /// A list with a statically known maximum.
    BoundedList(Box<Ty>, u32),
    /// A shape, by name.
    Record(String),
    /// An action reference with optional explicit parameter types (`None` = bare `action` wildcard; `Some([])` = explicit `action()`).
    Action(Option<Vec<Ty>>),
    /// Not yet known (only inside an `option` from `none`, a `list` from
    /// `[]`, or an untyped parameter).
    Unknown,
}

impl std::fmt::Display for Ty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        ids::fmt_ty(self, f)
    }
}

impl Ty {
    /// Whether a finite vocabulary is present, including under option/list/action.
    pub fn contains_enum(&self) -> bool {
        enums::contains(self)
    }
    /// An ordinary string, including a finite string vocabulary.
    pub fn is_string(&self) -> bool {
        matches!(self, Ty::String | Ty::Enum(_))
    }
    /// Whether any `?` remains.
    pub fn is_complete(&self) -> bool {
        match self {
            Ty::Unknown => false,
            Ty::Option(t) | Ty::List(t) | Ty::BoundedList(t, _) => t.is_complete(),
            Ty::Action(ps) => ps.as_deref().unwrap_or(&[]).iter().all(Ty::is_complete),
            _ => true,
        }
    }
    /// The most specific type both agree on, or `None` when they conflict.
    pub fn unify(&self, other: &Ty) -> Option<Ty> {
        ids::unify_ty(self, other)
    }
    /// Whether a value of this type may be passed where the roster spells `spec`.
    pub fn matches_roster(&self, spec: &str) -> bool {
        ids::matches_roster_ty(self, spec)
    }
    /// The roster's return spelling as a type.
    pub fn from_roster(spec: &str) -> Ty {
        ids::from_roster_ty(spec)
    }
}

type TaggedEnumVariant = (String, Vec<(String, Ty)>);

/// The shapes a file declares.
#[derive(Debug, Clone, Default)]
pub struct Shapes {
    /// Checked app route table, when declared. @ref LLP 1038 D2/D3.
    pub routes: Option<exact_route::Table>,
    /// Declared router slot name (`routes <slot>`), when declared.
    pub route_slot: Option<String>,
    /// Components bound directly to declarative routes (`LLP 1212` D2).
    pub route_components: std::collections::BTreeSet<String>,
    /// Declared typed path parameters `(route_name, param_name) -> kind` (`LLP 1209` D2).
    pub route_param_kinds: BTreeMap<(String, String), contract_syntax::RouteParamKindAst>,
    /// Declared typed query parameters `(route_name, query_name) -> kind` (`LLP 1212` D2).
    pub route_query_kinds: BTreeMap<(String, String), contract_syntax::RouteParamKindAst>,
    /// Declared tab root route names (`LLP 1212` E5).
    pub route_tabs: std::collections::BTreeSet<String>,
    /// Shape name → fields in order.
    pub map: BTreeMap<String, Vec<(String, Ty)>>,
    /// Lazily populated field-name → position index per wide shape (`records::ShapeFieldIndexes`).
    pub(crate) field_indexes: Arc<std::sync::Mutex<records::ShapeFieldIndexes>>,
    /// Declared payload-bearing `enum`s: name → variants `(variant, [(field, ty)])`.
    pub tagged_enums: BTreeMap<String, Vec<TaggedEnumVariant>>,
    /// The shapes the app declares, which `Shape(field=…)` builds
    /// (LLP 1035.005.000 D3); the compiler's own are left out.
    pub declared: std::collections::BTreeSet<String>,
    /// `fn` name → (parameter types, result type) (LLP 1017 P5).
    pub fns: BTreeMap<String, (Vec<Ty>, Ty)>,
    /// Validated build-time `data` bindings: name → (resolved type, canonical `Value::to_bytes()`) (`LLP 1234`).
    /// Stored as `Arc<[u8]>` so `Shapes` / `Checked` remain `Send + Sync` across thread boundaries.
    pub static_data: BTreeMap<String, (Ty, Arc<[u8]>)>,
    /// Which attribute names set style rows (lowering's table): their
    /// branches may mix a number and a string, one CSS value space.
    pub style_attr: Option<fn(&str) -> bool>,
    /// The app's strings tables, when it has them (LLP 1060 D1).
    pub strings: Option<Arc<strings::Strings>>,
    /// Action name → the first component that declares it: a statement
    /// naming one out of its scope is told where it is (LLP 1089 D10).
    pub actions: BTreeMap<String, String>,
    /// An action or `fn` named like a standard function → what it is and
    /// where it is declared (`shadows`).
    pub shadows: BTreeMap<(String, String), (&'static str, Span)>,
    /// Shape name → how deep its values can nest (LLP 1090 D2), once every
    /// shape's fields are known.
    pub depths: BTreeMap<String, u32>,
    /// Call statements refused as ambiguous (LLP 1089 D1): never checked as
    /// host commands too, so their refusal is the only one.
    pub ambiguous: std::collections::BTreeSet<Span>,
    /// The sounds the app declares, by path (LLP 1096 D1): a literal
    /// `playSound` source names one.
    pub sounds: std::collections::BTreeSet<String>,
    /// The native modules' sends that answer nothing, by program-unique
    /// name: a statement naming one sends it (LLP 1133.004 D5).
    pub effects: std::collections::BTreeSet<String>,
    view_events: BTreeMap<String, contract_syntax::ViewEvents>,
    /// Where `x.length` reads a record's field (`lists::LengthReads`).
    pub(crate) lengths: Arc<std::sync::Mutex<lists::LengthReads>>,
    /// Nominal shape resolved for each `base with { ... }` span (`records::RecordUpdateShapes`).
    pub(crate) record_updates: Arc<std::sync::Mutex<records::RecordUpdateShapes>>,
    /// Set while the expanded root is checked: a comparison a substituted
    /// child body makes is flagged here, and judged as written
    /// (`enums::check_authored_root`).
    pub(crate) expanded_comparison: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// Expression spans where a number-carried `Id<T, number>` widens to string.
    pub(crate) id_prints: Arc<std::sync::Mutex<std::collections::BTreeSet<Span>>>,
    track_list_maxima: bool,
    collections: Option<Box<collections::Collections>>,
    /// Declarations refused without stopping the check: each field of an origin
    /// collection's row the origin cannot hold. A full check reports them with its own;
    /// a reader of the declarations alone reports them as its refusals.
    pub refused: Vec<TypeError>,
}

impl Shapes {
    /// Whether an authored declaration enables tracking list maxima.
    pub fn tracks_list_maxima(&self) -> bool {
        self.track_list_maxima
    }

    /// Resolve a written type, refusing one no value of could cross every
    /// target ([`Shapes::bounded`]).
    pub fn resolve(&self, t: &TypeExpr) -> Result<Ty, TypeError> {
        let ty = self.resolve_unbounded(t)?;
        self.bounded(&ty, t.span())?;
        Ok(ty)
    }

    /// A field's position and borrowed type in a shape.
    pub fn field(&self, shape: &str, name: &str) -> Option<(usize, &Ty)> {
        records::field(self, shape, name)
    }
}

/// What a name refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ref {
    /// A state slot, by index in the component.
    Slot(u32),
    /// A derive, by index.
    Derive(u32),
    /// A resource, by index.
    Resource(u32),
    /// A mutation, by index (its value is `option<T>`).
    Mutation(u32),
    /// An action, by index.
    Action(u32),
    /// A prop, by index.
    Prop(u32),
    /// An action parameter, by index.
    Param(u32),
    /// A `for` item, `depth` region frames out (0 = innermost).
    Item(u32),
    /// A `for` item's position, `depth` region frames out (LLP 1062 D8).
    Index(u32),
    /// A `match` binding, `depth` region frames out.
    Bound(u32),
    /// A name an inline `match` expression binds; the index is lowering's.
    Local(u32),
}

/// A stack of scopes: component declarations at the bottom, then action
/// parameters or region frames.
#[derive(Debug, Clone, Default)]
pub struct Scope {
    // Branches own their stacks, and shared frames remain immutable.
    frames: Vec<Arc<Frame>>,
    // Inside an action's body, where geometry reads are allowed (LLP 1051.000 D2).
    action: bool,
    // The component whose declarations are the bottom frame; empty for a
    // scope of values alone.
    component: Arc<str>,
    // Authored sites of earlier named origin adds and their local indices.
    // Bare reads and status calls still use the ordinary frames.
    write_ids: Vec<(Span, u32)>,
    action_captures: Option<Arc<[usize]>>,
    paginated: Arc<[u32]>,
}

impl Scope {
    /// The component this scope belongs to, for a refusal that names it.
    pub fn component(&self) -> &str {
        &self.component
    }

    /// Bind an origin `add` write's made key for expressions after the write in this
    /// action block (LLP 1203.001 §9).
    pub fn push_write_id(&mut self, site: Span, local: u32) {
        self.write_ids.push((site, local));
    }

    /// The local index holding the id drawn by an earlier write in scope.
    pub fn write_id(&self, site: Span) -> Option<u32> {
        self.write_ids
            .iter()
            .rev()
            .find_map(|&(at, local)| (at == site).then_some(local))
    }

    /// Mark this scope as an action's body: geometry reads are allowed here
    /// and nowhere else (LLP 1051.000 D2).
    pub fn enter_action(&mut self) {
        self.action = true;
    }

    /// Leave an action's body (a walker reusing one scope across bodies).
    pub fn leave_action(&mut self) {
        self.action = false;
    }

    /// Whether this scope is an action's body.
    pub fn in_action(&self) -> bool {
        self.action
    }

    /// Push a non-region frame (component declarations, action parameters).
    pub fn push(&mut self, names: Vec<(String, Ref, Ty)>) {
        self.frames.push(Arc::new(Frame::new(names, false)));
    }

    /// Push a region frame binding at most one name (`for` item or `match` binding).
    pub fn push_region(&mut self, name: Option<(String, Ref, Ty)>) {
        self.frames
            .push(Arc::new(Frame::new(name.into_iter().collect(), true)));
    }

    /// Push a `for` row's frame: its item, and its position when named.
    pub fn push_each(&mut self, item: &str, index: Option<&str>, ty: Ty) {
        let mut names = vec![(item.to_string(), Ref::Item(0), ty)];
        names.extend(index.map(|i| (i.to_string(), Ref::Index(0), Ty::Number)));
        self.frames.push(Arc::new(Frame::new(names, true)));
    }

    /// The one value name in scope `name` most plausibly misspells. Actions
    /// are the driver's to suggest (it knows the handler's position), and a
    /// generated name (`count#2`, `x@1`) is never offered.
    pub fn suggest(&self, name: &str) -> Option<&str> {
        let names = self
            .frames
            .iter()
            .flat_map(|f| f.names.iter())
            .filter_map(|(n, _, t)| {
                (!matches!(t, Ty::Action(_)) && !n.contains(['#', '@'])).then_some(n.as_str())
            });
        contract_syntax::suggestion(name, names)
    }

    /// Add a name at the end of frame `at`, copying the frame only when
    /// another scope shares it.
    pub(crate) fn push_name_at(&mut self, at: usize, entry: (String, Ref, Ty)) {
        Arc::make_mut(&mut self.frames[at]).push_name(entry);
    }

    /// Pop the innermost frame.
    pub fn pop(&mut self) {
        self.frames.pop();
    }

    /// How many region frames are on the stack.
    pub fn region_depth(&self) -> u32 {
        self.frames.iter().filter(|f| f.region).count() as u32
    }

    /// Resolve a name. `Item`/`Bound` come back with their depth from the
    /// innermost region frame. The type borrows its immutable scope frame.
    pub fn lookup(&self, name: &str) -> Option<(Ref, &Ty)> {
        let mut depth = 0u32;
        for frame in self.frames.iter().rev() {
            if let Some(i) = frame.find(name) {
                let (_, r, t) = &frame.names[i];
                let r = match r {
                    Ref::Item(_) => Ref::Item(depth),
                    Ref::Index(_) => Ref::Index(depth),
                    Ref::Bound(_) => Ref::Bound(depth),
                    other => *other,
                };
                return Some((r, t));
            }
            if frame.region {
                depth += 1;
            }
        }
        None
    }
}

/// The inferred types of one component's declarations.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ComponentTypes {
    /// The component's name.
    pub name: String,
    /// Prop types, in declaration order.
    pub props: Vec<Ty>,
    /// Slot types.
    pub slots: Vec<Ty>,
    /// Derive types.
    pub derives: Vec<Ty>,
    /// Resource types (their declared shapes).
    pub resources: Vec<Ty>,
    /// Mutation reply types, `T` (the name reads as `option<T>`).
    pub mutations: Vec<Ty>,
    /// Action parameter types, per action.
    pub actions: Vec<Vec<Ty>>,
    /// The data seam's signatures (LLP 1027 D2): for each source name a
    /// `resource` or a `send` uses, its parameter types and result type,
    /// unified across every use — a disagreement is `type-source-signature`.
    pub sources: BTreeMap<String, (Vec<Ty>, Ty)>,
    surfaces: SurfaceArguments,
}

/// Record one use of data source `source` in the component's signature
/// table, unifying with the uses before it: one source, one signature.
pub(crate) fn record_source(
    ct: &mut ComponentTypes,
    source: &str,
    params: Vec<Ty>,
    result: Ty,
    span: Span,
) -> Result<(), TypeError> {
    // Runner sources and the host account reader each fill their reader's shape.
    // The source table names the source with the first reader's signature.
    if source == "exactAccount" || exact_plan::runner_owned_source(source) {
        ct.sources
            .entry(source.to_string())
            .or_insert((params, result));
        return Ok(());
    }
    let Some((have_params, have_result)) = ct.sources.get(source) else {
        ct.sources.insert(source.to_string(), (params, result));
        return Ok(());
    };
    if have_params.len() != params.len() {
        return err(
            "type-source-signature",
            format!(
                "`{source}` takes {} arguments here and {} elsewhere: one source, one signature",
                params.len(),
                have_params.len()
            ),
            span,
        );
    }
    let mut unified = Vec::with_capacity(params.len());
    for (i, (a, b)) in have_params.iter().zip(&params).enumerate() {
        match a.unify(b) {
            Some(u) => unified.push(u),
            None => {
                return err(
                    "type-source-signature",
                    format!("`{source}` takes `{b}` as argument {i} here and `{a}` elsewhere: one source, one signature"),
                    span,
                )
            }
        }
    }
    let result = match have_result.unify(&result) {
        Some(u) => u,
        None => {
            return err(
                "type-source-signature",
                format!("`{source}` answers `{result}` here and `{have_result}` elsewhere: one source, one signature"),
                span,
            )
        }
    };
    ct.sources.insert(source.to_string(), (unified, result));
    Ok(())
}

/// A checked component file and the exact expansion its types describe.
/// Later passes borrow this result instead of repeating component expansion.
pub struct Checked<'a> {
    /// Authored declarations, retained for scopes and source locations.
    pub file: &'a File,
    /// Inferred types, including the expanded root's lifted declarations.
    pub types: Types,
    /// The root and row ownership used during inference.
    pub expanded: contract_syntax::Expanded,
}

/// Everything the checker learned.
#[derive(Debug, Clone, Default)]
pub struct Types {
    /// Shapes.
    pub shapes: Shapes,
    /// Per component, in file order.
    pub components: Vec<ComponentTypes>,
}

impl Types {
    /// The component's declaration scope: props, slots, derives, resources, actions.
    pub fn component_scope(&self, c: &Component, ct: &ComponentTypes) -> Scope {
        #[cfg(test)]
        component::SCOPE_BUILDS.with(|count| count.set(count.get() + 1));
        let mut names = Vec::new();
        for (i, p) in c.props.iter().enumerate() {
            names.push((p.name.clone(), Ref::Prop(i as u32), ct.props[i].clone()));
        }
        for (j, p) in c.injects.iter().enumerate() {
            let i = c.props.len() + j;
            names.push((p.name.clone(), Ref::Prop(i as u32), ct.props[i].clone()));
        }
        for (i, s) in c.states.iter().enumerate() {
            names.push((s.name.clone(), Ref::Slot(i as u32), ct.slots[i].clone()));
        }
        for (i, d) in c.derives.iter().enumerate() {
            names.push((d.name.clone(), Ref::Derive(i as u32), ct.derives[i].clone()));
        }
        for (i, r) in c.resources.iter().enumerate() {
            names.push((
                r.name.clone(),
                Ref::Resource(i as u32),
                ct.resources[i].clone(),
            ));
        }
        for (i, m) in c.mutations.iter().enumerate() {
            names.push((
                m.name.clone(),
                Ref::Mutation(i as u32),
                Ty::Option(Box::new(ct.mutations[i].clone())),
            ));
        }
        if self
            .shapes
            .map
            .contains_key(contract_syntax::EXACT_RM_SHAPE)
            && !names
                .iter()
                .any(|(n, _, _)| n == contract_syntax::EXACT_RM_RESOURCE)
        {
            names.push((
                contract_syntax::EXACT_RM_RESOURCE.into(),
                Ref::Resource(u32::MAX),
                Ty::Record(contract_syntax::EXACT_RM_SHAPE.into()),
            ));
        }
        if self.shapes.route_components.contains(&c.name) {
            if let Some(slot) = &self.shapes.route_slot {
                if !names.iter().any(|(n, _, _)| n == slot) {
                    names.push((
                        slot.clone(),
                        Ref::Slot(u32::MAX),
                        Ty::Record("Router".into()),
                    ));
                }
            }
        }
        for (i, a) in c.actions.iter().enumerate() {
            names.push((
                a.name.clone(),
                Ref::Action(i as u32),
                Ty::Action(Some(ct.actions[i].clone())),
            ));
        }
        let mut scope = Scope {
            component: Arc::from(c.name.as_str()),
            action_captures: calls::captures(c),
            paginated: pages::indices(c),
            ..Scope::default()
        };
        scope.push(names);
        scope
    }
}

/// A source's argument. The seam's signature (LLP 1027 D2) is built from
/// the call sites, so a literal `[]` or `none` (or `some(…)` of one) passed
/// to a source has nothing to complete its `?` and is refused here, at the
/// argument. Any other argument is inferred as it stands: a state a later
/// action writes is `?` now and complete once every body has been checked,
/// which the seam's final pass confirms.
pub(crate) fn source_argument(
    arg: &Expr,
    source: &str,
    scope: &Scope,
    shapes: &Shapes,
) -> Result<Ty, TypeError> {
    fn untyped_literal(e: &Expr) -> bool {
        match e {
            Expr::None(_) => true,
            Expr::List(items, _) => items.iter().all(untyped_literal),
            Expr::Some(inner, _) => untyped_literal(inner),
            _ => false,
        }
    }
    let t = infer(arg, scope, shapes)?;
    if t.is_complete() || !untyped_literal(arg) {
        return Ok(t);
    }
    err(
        "type-cannot-infer",
        format!(
            "cannot infer what `{t}` passes to `{source}`: nothing here says its type; pass a typed value (a state, `some(x)`, a list from a source or `map`/`filter`)"
        ),
        arg.span(),
    )
}

/// `t`, a use's argument, as the declared type of the prop it fills
/// ([`Expr::Typed`]): `none`'s `option<?>` becomes the declared option. A
/// state's declared type, which is an `Expr::Typed` too, is refused in its
/// own words by `component::state_type` before this runs.
pub fn ascribe(
    t: &Ty,
    expr: &Expr,
    declared: &TypeExpr,
    shapes: &Shapes,
    span: Span,
    scope: &Scope,
) -> Result<Ty, TypeError> {
    let declared = shapes.resolve(declared)?;
    match fits(&declared, t, expr, scope, shapes) {
        Some(t) => Ok(t),
        None => err(
            "type-prop",
            format!("this argument is `{t}`, where the prop is declared `{declared}`"),
            span,
        ),
    }
}

/// `t`, `expr`'s inferred type, as `declared` when it fits.
pub(crate) fn fits(
    declared: &Ty,
    t: &Ty,
    expr: &Expr,
    scope: &Scope,
    shapes: &Shapes,
) -> Option<Ty> {
    checks::accepts_expr(declared, expr, t, scope, shapes).then(|| {
        if declared.contains_enum() || declared.contains_list_maximum() {
            declared.clone()
        } else {
            declared.unify(t).expect("accepted types unify")
        }
    })
}

/// Infer an expression's type in `scope`, refusing one no value of could
/// cross every target ([`Shapes::bounded`]): `some`, `map` and the roster's
/// options and lists are where an inferred type grows.
pub fn infer(e: &Expr, scope: &Scope, shapes: &Shapes) -> Result<Ty, TypeError> {
    let t = infer_unbounded(e, scope, shapes)?;
    shapes.bounded(&t, e.span())?;
    Ok(t)
}

fn infer_unbounded(e: &Expr, scope: &Scope, shapes: &Shapes) -> Result<Ty, TypeError> {
    Ok(match e {
        Expr::Number(..) => Ty::Number,
        Expr::Str(..) => Ty::String,
        Expr::Bool(..) => Ty::Bool,
        Expr::Template(parts, _) => {
            for p in parts {
                if let TemplatePart::Expr(x) = p {
                    let t = infer(x, scope, shapes)?;
                    if !matches!(t, Ty::Number | Ty::String | Ty::Enum(_) | Ty::Bool) {
                        let hint = if matches!(t, Ty::Id(..)) {
                            ": format an opaque `Id<T>` explicitly with `formatId(...)`"
                        } else {
                            ""
                        };
                        return crate::err_for_type(&t,
                            "type-template-part",
                            format!("a template part must be a number, string, or bool, not `{t}`{hint}"),
                            x.span(),
                        );
                    }
                }
            }
            Ty::String
        }
        Expr::None(_) => Ty::Option(Box::new(Ty::Unknown)),
        // `[a, b]`'s items unify as the arms of `?:` do (LLP 1088 §9.1).
        // `[]` is a `list<?>` as `none` is an `option<?>`: the other arm of a
        // `match` or `?:`, a declared `list<T>`, or a write into the state
        // it initializes fills the `?` through `unify`.
        Expr::List(items, _) => {
            let item = lists::literal(items, |_, x| infer(x, scope, shapes))?;
            if shapes.track_list_maxima {
                Ty::BoundedList(Box::new(item), items.len() as u32)
            } else {
                Ty::List(Box::new(item))
            }
        }
        Expr::Some(inner, _) => {
            let t = infer(inner, scope, shapes)?;
            held::value(&t, inner, "`some(…)`")?;
            Ty::Option(Box::new(t))
        }
        Expr::NamedArg(_, _, span) => {
            return err(
                "type-named-argument",
                "named arguments go to a component use, a shape's call (`Row(title=…)`), `empty(…)`, `t(…)`, a canvas `surface=` binding and `share`, `scrollIntoView`; another call's arguments are positional",
                *span,
            )
        }
        Expr::Hole(_) => Ty::Unknown,
        Expr::OutcomeIs { subject, span, .. } => {
            let t = infer(subject, scope, shapes)?;
            if t == Ty::Unknown {
                return Ok(Ty::Bool);
            }
            return err(
                "type-outcome-subject",
                format!(
                    "`is Ok|Pending|Failed|Idle` requires an unshadowed `resource` or `mutation`, given `{t}`"
                ),
                *span,
            );
        }
        Expr::Ident(name, span) => match scope.lookup(name) {
            Some(_) if shapes.collections.as_ref().is_some_and(|c| c.reads.contains(span)) => {
                return err(
                    "type-collection-window",
                    format!("rename the value shadowing `{name}` to read that collection in one windowed list"),
                    *span,
                );
            }
            Some((_, t)) => t.clone(),
            None => {
                if let Some((ty, _)) = shapes.static_data.get(name) {
                    return Ok(ty.clone());
                }
                if let Some(collections) = &shapes.collections {
                    if let Some(decl) = collections.collection(name, *span) {
                        if collections.reads.contains(span) {
                            return Ok(Ty::List(Box::new(Ty::Record(decl.shape.clone()))));
                        }
                        return Err(collections::window_error(name, *span));
                    }
                    if let Some(StatusRef::Write(_)) = collections.status(name, *span) {
                        return err(
                            "type-write-result-value",
                            format!("read `{name}` with `pending({name})`, `failed({name})` or `failure({name})`"),
                            *span,
                        );
                    }
                }
                let hint = if name.contains('-') {
                    " (a name may contain hyphens, as in CSS, so subtraction between two names needs spaces: `a - b`)".to_owned()
                } else {
                    scope
                        .suggest(name)
                        .map(|guess| format!("; did you mean `{guess}`?"))
                        .unwrap_or_default()
                };
                return crate::err_dependent(name == "?",
                    "type-unknown-name",
                    format!("unknown name `{name}`{hint}"),
                    *span,
                );
            }
        },
        Expr::Member(obj, field, span) => {
            if let Some(site) = shapes.write_id_site(e) {
                if scope.write_id(site).is_some() {
                    return Ok(Ty::String);
                }
                return err(
                    "type-write-result-value",
                    "read a write result's `id` after a named origin `add` in the same action block",
                    obj.span(),
                );
            }
            let t = infer(obj, scope, shapes)?;
            match &t {
                Ty::Record(shape) => match shapes.field(shape, field) {
                    Some((_, ft)) => ft.clone(),
                    None => return Err(shapes.unknown_field(shape, field, *span)),
                },
                Ty::Option(inner) => return Err(checks::option_field_error(&t, inner, field, shapes, *span)),
                other => {
                    // `xs.length`, `xs.map`: the web's properties and methods.
                    let fix = match field.as_str() {
                        "length" | "map" | "filter" | "join" | "includes" | "startsWith"
                        | "endsWith" | "concat" | "slice" | "indexOf" | "split" | "count"
                        | "size" => {
                            format!(": {}", contract_syntax::idioms::method_fix(field))
                        }
                        _ => String::new(),
                    };
                    return crate::err_for_type(other,
                        "type-not-a-record",
                        format!("`{other}` has no fields{fix}"),
                        *span,
                    )
                }
            }
        }
        Expr::Call(name, args, span) => return calls::infer_call(name, args, *span, scope, shapes),
        Expr::RecordUpdate { base, fields, span } => {
            return records::infer_record_update(base, fields, *span, scope, shapes)
        }
        Expr::Unary(op, inner, span) => {
            if let Some(e) = calls::unquoted_token(*op, inner, scope, *span) {
                return Err(e);
            }
            let t = infer(inner, scope, shapes)?;
            if t == Ty::Unknown {
                return Ok(Ty::Unknown);
            }
            match (op, &t) {
                (UnOp::Neg, Ty::Number) => Ty::Number,
                (UnOp::Not, Ty::Bool) => Ty::Bool,
                _ => {
                    return err(
                        "type-operand",
                        format!("cannot apply `{op:?}` to `{t}`"),
                        *span,
                    )
                }
            }
        }
        Expr::Binary(op, a, b, span) => {
            // `==` and `!=` judge a string literal against an enum operand.
            let (ta, tb) = if matches!(op, BinOp::Eq | BinOp::Ne) {
                let ta = enums::operand(a, b, scope, shapes)?;
                (ta, enums::operand(b, a, scope, shapes)?)
            } else {
                (infer(a, scope, shapes)?, infer(b, scope, shapes)?)
            };
            if matches!(op, BinOp::Eq | BinOp::Ne) {
                held::compared(&ta, &tb, *span)?;
            }
            // An operand still `?` (a derive not yet settled in the fixpoint)
            // defers the whole expression; the fixpoint retries it.
            if ta == Ty::Unknown || tb == Ty::Unknown {
                return Ok(match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => Ty::Unknown,
                    _ => Ty::Bool,
                });
            }
            match op {
                BinOp::Add => match (&ta, &tb) {
                    (Ty::Number, Ty::Number) => Ty::Number,
                    (a, b) if a.is_string() && b.is_string() => Ty::String,
                    // @ref LLP 1116.016 D5 — `"Total: " + n` is a template.
                    (a, b)
                        if (a.is_string() && matches!(b, Ty::Number | Ty::Bool))
                            || (b.is_string() && matches!(a, Ty::Number | Ty::Bool)) =>
                    {
                        return err(
                            "type-operand",
                            format!("`+` joins two strings, given `{ta}` and `{tb}`: write a template, `` `Total: ${{n}}` `` for `\"Total: \" + n`"),
                            *span,
                        )
                    }
                    _ => {
                        if let Some(e) = ids::refuse_op("`+`", &ta, &tb, *span) {
                            return Err(e);
                        }
                        return err(
                            "type-operand",
                            format!(
                                "`+` needs two numbers or two strings, given `{ta}` and `{tb}`"
                            ),
                            *span,
                        )
                    }
                },
                BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                    if let Some(e) = ids::refuse_op("arithmetic", &ta, &tb, *span) {
                        return Err(e);
                    }
                    if ta != Ty::Number || tb != Ty::Number {
                        return err(
                            "type-operand",
                            format!("arithmetic needs numbers, given `{ta}` and `{tb}`"),
                            *span,
                        );
                    }
                    Ty::Number
                }
                // Two strings compare as JavaScript's `IsLessThan` does: in
                // UTF-16 code-unit order (LLP 1088 D1).
                BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    if let Some(e) = ids::refuse_op("ordering", &ta, &tb, *span) {
                        return Err(e);
                    }
                    if !(ta == Ty::Number && tb == Ty::Number || ta.is_string() && tb.is_string()) {
                        return err(
                            "type-operand",
                            format!(
                                "comparison needs two numbers or two strings, given `{ta}` and `{tb}`"
                            ),
                            *span,
                        );
                    }
                    Ty::Bool
                }
                BinOp::Eq | BinOp::Ne => {
                    ids::check_eq(&ta, &tb, a.span(), b.span(), *span, shapes)?;
                    if ta.unify(&tb).is_none() {
                        return Err(checks::option_compare_error(&ta, &tb, *span));
                    }
                    Ty::Bool
                }
                BinOp::And | BinOp::Or => {
                    if ta != Ty::Bool || tb != Ty::Bool {
                        return err(
                            "type-operand",
                            format!("`{op:?}` needs bools, given `{ta}` and `{tb}`"),
                            *span,
                        );
                    }
                    Ty::Bool
                }
            }
        }
        Expr::Ternary(..) | Expr::Match { .. } => {
            let (ta, tb) = arms(e, scope, shapes, infer)?;
            ta.unify(&tb).ok_or_else(|| disagree(e, &ta, &tb))?
        }
        Expr::ParseId {
            entity,
            carrier,
            expr,
            ..
        } => ids::infer_parse_id(entity, *carrier, expr, scope, shapes)?,
        Expr::EnumVariant {
            enum_name,
            variant,
            args,
            span,
        } => tagged_enums::infer_variant(enum_name, variant, args, *span, scope, shapes)?,
        Expr::EnumMatch {
            subject,
            outcome,
            arms,
            span,
        } => match_arms::infer_expr_match(
            e,
            subject,
            outcome.as_deref(),
            arms,
            *span,
            scope,
            shapes,
        )?,
        Expr::Let {
            name, value, body, ..
        } => {
            let t = infer(value, scope, shapes)?;
            let mut inner = scope.clone();
            inner.push(vec![(name.clone(), Ref::Local(0), t)]);
            infer(body, &inner, shapes)?
        }
        Expr::Typed(value, ty, span) => {
            let t = infer(value, scope, shapes)?;
            ascribe(&t, value, ty, shapes, *span, scope)?
        }
        Expr::Arrow { span, .. } => {
            return err(
                "type-arrow-position",
                "an arrow function is only the callback of `map`, `filter` or `sortBy`: `xs.map((item, index) => …)`, `sortBy(xs, item => key)`",
                *span,
            )
        }
    })
}

/// Infer `e`, recording every nested `Expr::Ternary`'s own inferred type into `memo`
/// in a single O(|e|) pass (`LLP 1243.000` D2.7). Lowering calls this once on the
/// outermost ternary so nested ternaries read their exact own type without O(k^2)
/// re-inference or altering mixed-carrier `Id<T>` `ToString` placement.
pub fn infer_recording_ternaries(
    e: &Expr,
    scope: &Scope,
    shapes: &Shapes,
    memo: &mut std::collections::HashMap<*const Expr, Option<Ty>>,
) -> Result<Ty, TypeError> {
    match e {
        Expr::Ternary(c, a, b, _) => {
            let tc = infer(c, scope, shapes)?;
            if tc != Ty::Bool {
                memo.insert(e as *const Expr, None);
                return crate::err_for_type(
                    &tc,
                    "type-condition",
                    format!("a condition must be a bool, given `{tc}`"),
                    c.span(),
                );
            }
            let ta = infer_recording_ternaries(a, scope, shapes, memo)?;
            let tb = infer_recording_ternaries(b, scope, shapes, memo)?;
            match ta.unify(&tb) {
                Some(ty) => {
                    memo.insert(e as *const Expr, Some(ty.clone()));
                    Ok(ty)
                }
                None => {
                    memo.insert(e as *const Expr, None);
                    Err(disagree(e, &ta, &tb))
                }
            }
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => {
            let ts = infer(subject, scope, shapes)?;
            let Ty::Option(inner) = ts else {
                return crate::err_for_type(
                    &ts,
                    "type-match-subject",
                    format!("`match` needs an option, given `{ts}`"),
                    subject.span(),
                );
            };
            let mut inner_scope = scope.clone();
            inner_scope.push(vec![(var.clone(), Ref::Local(0), (*inner).clone())]);
            let ta = infer_recording_ternaries(some, &inner_scope, shapes, memo)?;
            let tb = infer_recording_ternaries(none, scope, shapes, memo)?;
            ta.unify(&tb).ok_or_else(|| disagree(e, &ta, &tb))
        }
        Expr::Let {
            name, value, body, ..
        } => {
            let t = infer_recording_ternaries(value, scope, shapes, memo)?;
            let mut inner = scope.clone();
            inner.push(vec![(name.clone(), Ref::Local(0), t)]);
            infer_recording_ternaries(body, &inner, shapes, memo)
        }
        Expr::Typed(value, ty, span) => {
            let t = infer_recording_ternaries(value, scope, shapes, memo)?;
            ascribe(&t, value, ty, shapes, *span, scope)
        }
        _ => infer(e, scope, shapes),
    }
}

/// The two arms of a ternary or a `match`, each typed by `leaf` once the
/// condition is a bool or the subject an option.
pub(crate) fn arms(
    e: &Expr,
    scope: &Scope,
    shapes: &Shapes,
    leaf: fn(&Expr, &Scope, &Shapes) -> Result<Ty, TypeError>,
) -> Result<(Ty, Ty), TypeError> {
    match e {
        Expr::Ternary(c, a, b, _) => {
            // Naming the type defers a condition still `?` (a derive the fixpoint has
            // not settled) the way `Binary` does: the message carries `?`, the
            // round skips it, and the strict pass reports what never types.
            let tc = infer(c, scope, shapes)?;
            if tc != Ty::Bool {
                return crate::err_for_type(
                    &tc,
                    "type-condition",
                    format!("a condition must be a bool, given `{tc}`"),
                    c.span(),
                );
            }
            Ok((leaf(a, scope, shapes)?, leaf(b, scope, shapes)?))
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => {
            let ts = infer(subject, scope, shapes)?;
            let Ty::Option(inner) = ts else {
                return crate::err_for_type(
                    &ts,
                    "type-match-subject",
                    format!("`match` needs an option, given `{ts}`"),
                    subject.span(),
                );
            };
            let mut inner_scope = scope.clone();
            inner_scope.push(vec![(var.clone(), Ref::Local(0), (*inner).clone())]);
            Ok((
                leaf(some, &inner_scope, shapes)?,
                leaf(none, scope, shapes)?,
            ))
        }
        _ => unreachable!("a ternary or a `match`"),
    }
}

/// Two arm types where one was needed.
pub(crate) fn disagree(e: &Expr, ta: &Ty, tb: &Ty) -> TypeError {
    let what = match e {
        Expr::Match { .. } => "`match` arms disagree",
        _ => "branches disagree",
    };
    TypeError::new(
        "type-branches",
        format!("{what}: `{ta}` and `{tb}`"),
        e.span(),
    )
}

/// Check shared shapes and functions, including a module without a root component.
/// Navigation uses the same declaration rules as executable compilation.
/// `strings` are the app's tables, which a `t(...)` in a `fn` body is checked against.
pub fn check_declarations(
    file: &File,
    strings: Option<Arc<strings::Strings>>,
) -> Result<Shapes, TypeError> {
    let mut shapes = Shapes {
        strings,
        view_events: file.view_events.clone(),
        track_list_maxima: list_maximum::declared_in(file),
        ..Shapes::default()
    };
    for c in &file.components {
        for a in &c.actions {
            shapes
                .actions
                .entry(a.name.clone())
                .or_insert_with(|| c.name.clone());
        }
    }
    shadows::declare(file, &mut shapes);
    shapes.sounds = file.sounds.iter().map(|s| s.source.clone()).collect();
    shapes.effects = (file.modules.iter())
        .filter(|m| m.kind == contract_syntax::ModuleKind::Send && m.answers.is_none())
        .map(|m| m.name.clone())
        .collect();
    routes::declare(file, &mut shapes)?;
    selection::declare(&mut shapes);
    geometry::declare(&mut shapes);
    decorations::declare(&mut shapes);
    failure::declare(&mut shapes);
    for s in &file.shapes {
        if shapes.map.contains_key(&s.name) {
            // A compiler-declared shape (`Geometry`, `Failure`, `Router`, …) is not a second declaration
            // of the app's own.
            let message = if shapes.declared.contains(&s.name) {
                format!("shape `{}` declared twice", s.name)
            } else {
                format!(
                    "`{}` is a shape the compiler declares; name the app's shape another way",
                    s.name
                )
            };
            return err("type-duplicate-shape", message, s.span);
        }
        shapes.map.insert(s.name.clone(), Vec::new());
        shapes.declared.insert(s.name.clone());
    }
    tagged_enums::register_names(file, &mut shapes)?;
    check_shape_cycles(file, &shapes)?;
    tagged_enums::declare(file, &mut shapes)?;
    for s in &file.shapes {
        let mut fields = Vec::new();
        for f in &s.fields {
            let holder = format!("field `{}` of shape `{}`", f.name, s.name);
            fields.push((f.name.clone(), shapes.resolve_value(&f.ty, &holder)?));
        }
        shapes.map.insert(s.name.clone(), fields);
    }
    // Built-in host resource shapes (`LLP 1259.004`): registered after `file.shapes` so user
    // declarations shadow cleanly, and excluded from `shapes.declared` so apps cannot construct
    // fake host records.
    selection::declare_host_shapes(&mut shapes);
    shapes.measure_shapes();
    for s in &file.shapes {
        shapes.bounded(&Ty::Record(s.name.clone()), s.span)?;
    }
    for decl in &file.enums {
        shapes.bounded(&Ty::TaggedEnum(decl.name.clone()), decl.span)?;
    }
    shapes.collections = collections::declare(file, &shapes)?;
    shapes.refused = collections::unheld_fields(file, &shapes);
    static_data::declare(file, &mut shapes)?;
    // `fn`s (LLP 1017 P5): signatures first, then each body in a scope of
    // its parameters only — pure by construction — against the declared
    // result; a cycle through calls is refused, since a body is expanded
    // where it is called.
    //
    // A `fn` named like a roster entry shadows it, in every expression of
    // the program, as a JavaScript function declared over a global does:
    // a later roster that gains the name never breaks an app that had it
    // first.
    for f in &file.fns {
        // @ref LLP 1035.005.000 D3 — `Name(…)` builds a declared shape.
        if shapes.declared.contains(&f.name) || records::COMPILER_RECORDS.contains(&f.name.as_str())
        {
            return err(
                "type-fn-shape-name",
                format!(
                    "`fn {}` has a shape's name, and `{}(field=…)` builds that shape: pick another",
                    f.name, f.name
                ),
                f.span,
            );
        }
        if shapes.static_data.contains_key(&f.name) {
            return err(
                "type-duplicate-data",
                format!("`fn {}` collides with `data {}`", f.name, f.name),
                f.span,
            );
        }
        if shapes.fns.contains_key(&f.name) {
            return err(
                "type-duplicate-fn",
                format!("`fn {}` declared twice", f.name),
                f.span,
            );
        }
        let mut params = Vec::new();
        for p in &f.params {
            let Some(t) = &p.ty else {
                return err(
                    "type-fn-param",
                    format!("parameter `{}` of `fn {}` needs a type", p.name, f.name),
                    p.span,
                );
            };
            params.push(
                shapes.resolve_value(t, &format!("parameter `{}` of `fn {}`", p.name, f.name))?,
            );
        }
        let ret = shapes.resolve_value(&f.ret, &format!("the result of `fn {}`", f.name))?;
        shapes.fns.insert(f.name.clone(), (params, ret));
    }
    for f in &file.fns {
        let (params, ret) = &shapes.fns[&f.name];
        let mut scope = Scope::default();
        scope.push(
            f.params
                .iter()
                .enumerate()
                .map(|(i, p)| (p.name.clone(), Ref::Local(i as u32), params[i].clone()))
                .collect(),
        );
        let t = infer(&f.body, &scope, &shapes)?;
        if !checks::accepts_expr(ret, &f.body, &t, &scope, &shapes) {
            return err(
                "type-fn-return",
                format!("`fn {}` declares `{ret}` but its body is `{t}`", f.name),
                f.body.span(),
            );
        }
    }
    checks::check_function_cycles(file)?;
    Ok(shapes)
}

/// Check a file: shared declarations, then every component. The first
/// refusal, as [`check_all`] orders them.
pub fn check(file: &File, style_attr: fn(&str) -> bool) -> Result<Checked<'_>, TypeError> {
    check_with_sites(file, (false, true, true), style_attr, None)
        .0
        .map_err(|mut all| all.swap_remove(0))
}

/// Check a file and report every independent refusal (at most
/// [`MAX_REFUSALS`]), call sites first; `mapped` retains source provenance.
/// `style_attr` says which attribute names set style rows; `strings` are the
/// app's tables, which `t(...)` is checked against.
pub fn check_all(
    file: &File,
    mapped: bool,
    style_attr: fn(&str) -> bool,
    strings: Option<Arc<strings::Strings>>,
) -> Result<Checked<'_>, Vec<TypeError>> {
    check_with_sites(file, (mapped, true, true), style_attr, strings).0
}

/// Like [`check_all`], forcing full syntactic expansion of all components (used by explicit
/// inline-oracle lowering and differential checks).
pub fn check_all_expanded(
    file: &File,
    mapped: bool,
    style_attr: fn(&str) -> bool,
    strings: Option<Arc<strings::Strings>>,
) -> Result<Checked<'_>, Vec<TypeError>> {
    check_with_sites(file, (mapped, true, false), style_attr, strings).0
}

/// Like [`check_all`], also returning the typed [`HoleInfo`] map collected directly by the
/// hole pass so callers (`contract check`, `exact check`) never re-parse diagnostic prose.
pub fn check_all_with_holes(
    file: &File,
    mapped: bool,
    style_attr: fn(&str) -> bool,
    strings: Option<Arc<strings::Strings>>,
) -> (
    Result<Checked<'_>, Vec<TypeError>>,
    BTreeMap<Span, HoleInfo>,
) {
    check_with_sites(file, (mapped, true, true), style_attr, strings)
}

/// Check with declaration provenance and ownership identities, omitting caller spans.
pub fn check_all_for_verification(
    file: &File,
    style_attr: fn(&str) -> bool,
    strings: Option<Arc<strings::Strings>>,
) -> Result<Checked<'_>, Vec<TypeError>> {
    check_with_sites(file, (true, false, false), style_attr, strings).0
}

fn check_with_sites(
    file: &File,
    (capture_sites, capture_callers, allow_unexpanded): (bool, bool, bool),
    style_attr: fn(&str) -> bool,
    strings: Option<Arc<strings::Strings>>,
) -> (
    Result<Checked<'_>, Vec<TypeError>>,
    BTreeMap<Span, HoleInfo>,
) {
    if file.components.is_empty() {
        return (
            Err(vec![TypeError::new(
                "analyze-no-component",
                "a file needs a component".into(),
                Span::point(1, 1),
            )]),
            BTreeMap::new(),
        );
    }
    let mut shapes = match check_declarations(file, strings) {
        Ok(s) => s,
        Err(e) => return (Err(vec![e]), BTreeMap::new()),
    };
    if let Err(e) = account::partition(file) {
        return (Err(vec![e]), BTreeMap::new());
    }
    shapes.style_attr = Some(style_attr);
    // A call naming both a host command and an action in its component's
    // scope, refused before anything expands (LLP 1089 D1).
    let ambiguous = contract_syntax::inline::calls::ambiguous(file);
    shapes.ambiguous = ambiguous.iter().map(|a| a.span).collect();
    let mut types = Types {
        shapes,
        components: Vec::new(),
    };
    let root = &file.components[0];
    // The root's entry stands in until the root itself is checked.
    types.components.push(ComponentTypes {
        name: root.name.clone(),
        props: root
            .props
            .iter()
            .chain(&root.injects)
            .map(|p| {
                p.ty.as_ref()
                    .and_then(|t| types.shapes.resolve(t).ok())
                    .unwrap_or(Ty::Unknown)
            })
            .collect(),
        ..ComponentTypes::default()
    });
    let mut sink = Sink::default();
    for refusal in std::mem::take(&mut types.shapes.refused) {
        sink.push(refusal);
    }
    for a in &ambiguous {
        sink.push(TypeError::new(
            contract_syntax::inline::calls::Ambiguous::ID,
            a.message(),
            a.span,
        ));
    }
    posts::check_targets(file, &types.shapes.ambiguous, &mut sink);
    // Each component's calls of its own actions, expanded in its own scope
    // before any body is checked (LLP 1089 D7): a child's body holds them.
    let (called, refused) = contract_syntax::inline::calls::expand_file(file);
    if !refused.is_empty() {
        for e in refused {
            sink.push(TypeError::new(e.id, e.message, e.span));
        }
        // Unexpanded action calls still look like unknown host commands.
        return (Err(sink.errors), sink.holes);
    }
    vnext::check_children(&called, &mut types, &mut sink);
    // The root is checked against its inlined view, so a handler's real call
    // site (behind a child's prop) types the action's parameters.
    // The expanded root (LLP 1017 P4c): the inlined view plus every stateful
    // child's own declarations, lifted in — what lowering will lower.
    // A use that cannot be expanded is refused and left out; the rest of the
    // root is still checked, what it lacked reading as `?`.
    // Classify strictly closed-interface components that can stay unexpanded during frontend
    // checking (`LLP 1243.002` D4 / Wave 4), preventing O(2^D) slot blowup and O(U * |C|)
    // expansion cost before lowering.
    let unexpanded = if allow_unexpanded && sink.errors.is_empty() {
        closed::select_unexpanded(&called, &types)
    } else {
        std::collections::BTreeSet::new()
    };
    let (mut expanded, refused) = if !unexpanded.is_empty() {
        contract_syntax::inline::expand_checked_selective(&called, capture_callers, &unexpanded)
    } else if capture_callers {
        contract_syntax::expand_checked(&called, capture_sites)
    } else {
        contract_syntax::inline::expand_checked_for_verification(&called)
    };
    for e in refused {
        sink.push(TypeError::new(e.id, e.message, e.span));
    }
    owned::host_rows_by_placement(&called, &types, &expanded, &mut sink);
    if let Some(collections) = &types.shapes.collections {
        if let Err(e) = collections::check_placements(collections, &expanded, file) {
            sink.push(e);
            return (Err(sink.errors), sink.holes);
        }
    }
    sink.surfaces = capture_sites.then(BTreeMap::new);
    for e in tasks::starts_from_request(&expanded) {
        sink.push(e);
    }
    // A comparison in the expanded root is judged where it was written.
    if called.components.len() > 1 {
        types.shapes.expanded_comparison = Some(Arc::default());
    }
    let independent = vnext::check_root(file, &mut types, &expanded, &mut sink);
    types.components[0].surfaces = sink.surfaces.take().unwrap_or_default();
    enums::check_authored_root(&called, &expanded, &mut types, &mut sink);
    persist::check(file, &types, &expanded, &mut sink);
    enums::as_written(&mut types, |types| {
        vnext::check_file(file, types, &expanded, &mut sink)
    });
    // What lowering lowers: each caller's names renamed apart from what its
    // callees read, after the checks spoke in the author's (LLP 1089 D7).
    contract_syntax::hygiene(&mut expanded, file);
    let holes = sink.holes;
    if sink.errors.is_empty() {
        (
            Ok(Checked {
                file,
                types,
                expanded,
            }),
            holes,
        )
    } else {
        let mut errors = uses::prefer_call_sites(sink.errors, independent, file, &types, &expanded);
        for e in &mut errors {
            records::nominal(e, &types.shapes, file);
        }
        (Err(errors), holes)
    }
}

#[cfg(test)]
mod scope_tests;
