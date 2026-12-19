//! The abstract syntax tree.
pub use crate::colours::{ColorProfileDecl, DesignSource, ThemeDecl};
pub use crate::tap::{DragOffer, TapForm};
pub use crate::test_steps::{
    DragLeg, DuringOp, FetchAssertion, FetchCheck, LayoutOperand, StateComparison, Step, TestDecl,
};
use crate::Span;
use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU32;

pub mod vnext;
pub use vnext::*;
mod controls;
pub use controls::*;
mod collections;
pub(crate) use collections::CollectionSyntax;
pub use collections::{
    CollectionDecl, CollectionFieldPath, CollectionForm, CollectionOp, CollectionPartition,
    CollectionWrite, ServedFrom, SourceForm, SourceProfile, SourceWord, COMPOSITE_KEY,
};
#[cfg(test)]
mod extent_tests;
mod spelling;
pub use spelling::{edit_distance, one_spelling_edit, suggestion};
/// Authored source ranges beside the AST's diagnostic spans.
/// Compiler tooling consumes these; they never enter an executable plan.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NameSpans {
    /// Whole declarations beside their diagnostic token positions.
    pub extents: BTreeMap<Span, Span>,
    /// Declaration, local binding, or target name, keyed by its construct.
    pub names: BTreeMap<Span, Span>,
    /// Data source name in a resource or send, keyed by its construct.
    pub sources: BTreeMap<Span, Span>,
    /// Authored margin values for diagnostics on windowed flow roots.
    pub margin_values: BTreeMap<Span, (Span, Box<str>)>,
    pub(crate) expressions: ExpressionRanges,
    pub(crate) collections: Option<Box<CollectionSyntax>>,
    pub(crate) vnext: Option<Box<VNextSyntax>>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ExpressionRanges(pub(crate) HashMap<u32, Vec<(Span, Span)>>);

impl NameSpans {
    /// The complete authored extent, including operators and parentheses.
    pub fn expression(&self, expr: &Expr) -> Option<(Span, Span)> {
        let site = expr.site();
        let index = expr.expression_id()?.get() as usize - 1;
        self.expressions.0.get(&site.source_id)?.get(index).copied()
    }

    /// Include another source unit. Reuse of a source ID is refused before
    /// changing any records. Give each file a distinct ID with `parse_source`.
    pub fn extend(&mut self, other: Self) -> Result<(), u32> {
        for id in other.expressions.0.keys() {
            if self.expressions.0.contains_key(id) {
                return Err(*id);
            }
        }
        self.extents.extend(other.extents);
        self.names.extend(other.names);
        self.sources.extend(other.sources);
        self.margin_values.extend(other.margin_values);
        self.expressions.0.extend(other.expressions.0);
        if let Some(collections) = other.collections {
            let local = self.collections.get_or_insert_with(Box::default);
            local.declarations.extend(collections.declarations);
            local.writes.extend(collections.writes);
            local.reads.extend(collections.reads);
        }
        if let Some(vnext) = other.vnext {
            self.vnext_mut().extend(*vnext);
        }
        Ok(())
    }

    /// The exact identifier range, or the construct when it already names a token.
    pub fn name(&self, span: Span) -> Span {
        self.names.get(&span).copied().unwrap_or(span)
    }
}

/// The location of an element attribute in the parsed file.
pub struct AuthoredAttribute<'a> {
    attribute: &'a Attr,
    ranges: &'a NameSpans,
}

impl<'a> AuthoredAttribute<'a> {
    /// The attribute at this location in the parsed file.
    pub fn attribute(&self) -> &'a Attr {
        self.attribute
    }

    /// The first and last tokens of this attribute's ternary condition.
    pub fn condition_range(&self) -> Option<(Span, Span)> {
        let Expr::Ternary(condition, ..) = &self.attribute.value else {
            return None;
        };
        self.ranges.expression(condition)
    }
}

impl File {
    /// Visit the element attributes at their locations in this parsed file.
    pub fn authored_attributes(&self) -> impl Iterator<Item = AuthoredAttribute<'_>> {
        self.components
            .iter()
            .flat_map(|component| Node::walk(&component.view))
            .filter_map(|node| match node {
                Node::Element { attrs, .. } => Some(attrs),
                _ => None,
            })
            .flatten()
            .map(|attribute| AuthoredAttribute {
                attribute,
                ranges: &self.names,
            })
    }
}
/// A name a refused declaration or member declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hidden {
    /// The name, as written.
    pub name: String,
    /// The word that declared it (`fn`, `state`, `action`), or `use` for a
    /// name a refused `use` line imported.
    pub kind: String,
    /// The component whose member it named; `None` for a declaration.
    pub component: Option<String>,
    /// The first and last lines of that component, where alone its member's
    /// name is read; `None` for a declaration, and for a member of a
    /// component some of whose members are in another file.
    pub lines: Option<(u32, u32)>,
}

/// A native view's event names and argument types, shared with lowering.
pub type ViewEvents = std::sync::Arc<BTreeMap<String, Vec<String>>>;

/// One source file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct File {
    /// Parser-owned source ranges for navigation and provenance.
    pub names: NameSpans,
    /// The app's router declaration. @ref LLP 1038 D2/D3.
    pub routes: Option<RoutesDecl>,
    /// `use … from "…"` declarations, in order (LLP 1017 P8); resolved by
    /// the driver, which scopes each file's names (LLP 1091).
    pub uses: Vec<UseDecl>,
    /// `font "Name"` declarations, in order (LLP 1019 D1).
    pub fonts: Vec<FontDecl>,
    /// `sound "assets/…wav"` declarations, in order (LLP 1096 D1).
    pub sounds: Vec<SoundDecl>,
    /// `shape` declarations, in order.
    pub shapes: Vec<ShapeDecl>,
    /// Payload-bearing `enum` declarations, in order (LLP 1196 D2b).
    pub enums: Vec<EnumDecl>,
    /// `style` declarations, in order (LLP 1017 P6).
    pub styles: Vec<StyleDecl>,
    /// Named textarea decoration rows (LLP 1114.007).
    pub decorations: Vec<StyleDecl>,
    /// Loaded files' visible decoration aliases, by source identity.
    pub decoration_scopes: BTreeMap<u32, Vec<(String, String)>>,
    /// `atom` declarations: the inline atoms' source forms (LLP 1045.000 D3).
    pub atoms: Vec<StyleDecl>,
    /// Loaded files' visible atom aliases, by source identity.
    pub atom_scopes: BTreeMap<u32, Vec<(String, String)>>,
    /// `keyframes` declarations, in order (LLP 1055 D5): CSS `@keyframes`,
    /// scoped to their file as in CSS Modules (LLP 1091 D5).
    pub keyframes: Vec<KeyframesDecl>,
    /// `timeline` declarations, in order (LLP 1055.002 D1): clock timelines
    /// that `animation-timeline=Name` puts animations on.
    pub timelines: Vec<TimelineDecl>,
    /// `color-profile` declarations, in order (LLP 1100 D3).
    pub color_profiles: Vec<ColorProfileDecl>,
    /// The app's `theme` (LLP 1095 D4): the root file's only.
    pub theme: Option<ThemeDecl>,
    /// The app's design, `app.forma` (LLP 1121 D2), set by the driver.
    pub design: Option<DesignSource>,
    /// The designs of the packages the app's sources link (LLP 1121 D11),
    /// each `<name>.forma` beside its package's entry, set by the driver.
    pub package_designs: Vec<DesignSource>,
    /// The identities of the exported library components (LLP 1139 D0):
    /// each component a private package that ships a design declares in
    /// its entry, or re-exports there; set by the driver.
    pub library: Vec<String>,
    /// The names of the app's library packages (LLP 1139 D0): each linked
    /// package that is `"private": true` and ships a design; set by the
    /// driver.
    pub library_packages: Vec<String>,
    /// `fn` declarations, in order (LLP 1017 P5).
    pub fns: Vec<FnDecl>,
    /// `source` declarations (LLP 1162.001): the root file's only.
    pub sources: Vec<SourceDecl>,
    /// Native modules' sources and sends, read from packages (LLP 1133.001).
    pub modules: Vec<crate::ModuleDecl>,
    /// Events declared by app-local views, keyed by the resolved tag.
    pub view_events: BTreeMap<String, ViewEvents>,
    /// `test` declarations, in order (LLP 1017 P7) — normally in a file of
    /// their own beside the app, `app.test.contract`.
    pub tests: Vec<TestDecl>,
    /// Properties checked against test observations, never compiled.
    pub properties: Vec<PropertyDecl>,
    /// A test file's launch lines (`size`, `epoch`, `time-zone`, `locale`,
    /// `seed`, `before data`), which every test in the file opens with unless it names its
    /// own.
    pub launch: Vec<Step>,
    /// `component` declarations, in order. The first is the root.
    pub components: Vec<Component>,
    /// A members file's `members Name` block (LLP 1091.002 D2): members of
    /// the component `Name`, which lists this file.
    pub members: Option<Component>,
    /// Refusals left to the loader (LLP 1091.002).
    pub deferred: Vec<crate::members::Deferred>,
}
impl File {
    /// Rewrite every span's `source_id` across this parsed file (used to instantiate a
    /// normalized content-addressed cached AST at a new `source_id`, `LLP 1243.003` D2).
    pub fn remap_source_id(&mut self, source_id: u32) {
        use crate::spans::VisitSpans;
        self.visit_spans(&mut |span| span.source_id = source_id);
    }

    /// Describe an unknown component and the merged declarations in source order.
    /// Only refusal paths call this; valid uses allocate no diagnostic list.
    pub fn unknown_component_message(&self, name: &str) -> String {
        let names = self
            .components
            .iter()
            .map(|component| format!("`{}`", component.name))
            .collect::<Vec<_>>()
            .join(", ");
        let choices = if names.is_empty() {
            "no components are declared".to_owned()
        } else {
            format!("declared components: {names}")
        };
        format!("unknown component `{name}`; {choices}")
    }
}
/// `routes <slot>` with rows in declaration order. @ref LLP 1038 D2.
pub use crate::ast_routes::{
    RouteDecl, RouteGuardDecl, RouteParamKindAst, RoutePathParamDecl, RouteQueryParamDecl,
    RouteRedirectDecl, RoutesDecl,
};
/// A declared font family: its faces, each one file at a weight or a weight
/// range, and a style.
#[derive(Debug, Clone, PartialEq)]
pub struct FontDecl {
    /// The Contract alias; hosts bind this name to these bytes.
    pub name: String,
    /// Its faces.
    pub faces: Vec<FontFaceDecl>,
    /// Where.
    pub span: Span,
}
/// A declared sound (LLP 1096 D1): a WAV under the app's `assets/`, which
/// `playSound` and `playSounds` name by its path.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundDecl {
    /// App-relative WAV source, as `playSound` names it.
    pub source: String,
    /// Where.
    pub span: Span,
}
/// One face in a [`FontDecl`].
#[derive(Debug, Clone, PartialEq)]
pub struct FontFaceDecl {
    /// CSS weights 1–1000, low and high, as `@font-face`'s `font-weight`
    /// descriptor: one weight is both. `None` is the descriptor's `auto`, the
    /// file's own range (`font "Name" = "path"`).
    pub weight: Option<[u16; 2]>,
    /// Italic, rather than normal.
    pub italic: bool,
    /// App-relative TTF/OTF source.
    pub source: String,
    /// Where.
    pub span: Span,
}
/// `fn name(param: type, …): type = expr` — a pure function written in
/// Contract: one expression over its parameters and the roster, expanded
/// inline wherever it is called (LLP 1017 P5). No recursion, no loops, no
/// state: the escape for a price string or a palette choice, not for a
/// traversal, which is the data crate's.
#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    /// The name.
    pub name: String,
    /// Typed parameters.
    pub params: Vec<Param>,
    /// The declared result type.
    pub ret: TypeExpr,
    /// The body, one expression.
    pub body: Expr,
    /// Where.
    pub span: Span,
}
/// `source name(param: type, …) as shape T` or `as remote X3RS` and its request's lines
/// (LLP 1162.001 D1, LLP 1210.000 D4.1).
#[derive(Debug, Clone, PartialEq)]
pub struct SourceDecl {
    /// The source's name, which a `resource` or a `send` calls.
    pub name: String,
    /// Typed parameters.
    pub params: Vec<Param>,
    /// Declared reply profile (`shape` vs `remote X3RS`).
    pub profile: SourceProfile,
    /// The answer's shape (for `RemoteX3rs`, `string` carrying the wire/region handle).
    pub shape: TypeExpr,
    /// The request's lines, in order, as written; lowering reads them.
    pub lines: Vec<SourceLine>,
    /// Where.
    pub span: Span,
}
/// One line of a `source`: a key and the authored kinds of its words.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceLine {
    /// The key.
    pub key: String,
    /// Its words.
    pub words: Vec<SourceWord>,
    /// Where.
    pub span: Span,
}

/// `use A, B as C from "./file.contract"` — declarations of another Contract
/// file, named one by one, each optionally renamed in this file (LLP 1017 P8,
/// LLP 1091 D1/D2); never anything else (`contract-no-imports`).
#[derive(Debug, Clone, PartialEq)]
pub struct UseDecl {
    /// The names, in order; at least one.
    pub names: Vec<UseName>,
    /// The file, relative to this one.
    pub path: String,
    /// Where.
    pub span: Span,
}
/// One name a `use` brings: `Card`, or `Card as UiCard`.
#[derive(Debug, Clone, PartialEq)]
pub struct UseName {
    /// The declaration's name in the used file.
    pub name: String,
    /// The name in this file, when `as` renames it.
    pub alias: Option<String>,
    /// The declaration's name as written.
    pub span: Span,
}
impl UseName {
    /// The name this file reads it by.
    pub fn local(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }
}
/// `style Name`, `style Child = Base with`, or `style name(p: T)` — a named set
/// of style rows applied via `class=Name` or `style=[...]` (LLP 1017 P6, LLP 1223.001 D1).
#[derive(Debug, Clone, PartialEq)]
pub struct StyleDecl {
    /// The name.
    pub name: String,
    /// Optional base style name for `style Child = Base with ...` inheritance.
    pub base: Option<String>,
    /// Optional typed parameters for parameterized `style name(p: T)`.
    pub params: Vec<Param>,
    /// The rows, as attributes (literal for static styles; may reference `params` when parameterized).
    pub attrs: Vec<Attr>,
    /// Optional `@media (prefers-reduced-motion: reduce)` rows.
    pub reduced_motion: Vec<Attr>,
    /// Where.
    pub span: Span,
}
/// `keyframes Name`: CSS `@keyframes` (LLP 1055 D5).
#[derive(Debug, Clone, PartialEq)]
pub struct KeyframesDecl {
    /// The name `animation-name` refers to.
    pub name: String,
    /// The keyframes, in source order.
    pub frames: Vec<KeyframeDecl>,
    /// Where.
    pub span: Span,
}
/// `timeline Name`: a clock timeline (LLP 1055.002 D1). Every animation on
/// it starts in step with the others.
#[derive(Debug, Clone, PartialEq)]
pub struct TimelineDecl {
    /// The name `animation-timeline` refers to.
    pub name: String,
    /// Where.
    pub span: Span,
}
/// One line of a `keyframes` declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyframeDecl {
    /// Selectors as percentages: `from` is 0, `to` is 100.
    pub selectors: Vec<f64>,
    /// The values, literal.
    pub attrs: Vec<Attr>,
    /// Where.
    pub span: Span,
}
/// `shape Name` with its fields.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeDecl {
    /// The name.
    pub name: String,
    /// Fields in declaration order.
    pub fields: Vec<Field>,
    /// Where it was declared.
    pub span: Span,
}
/// `enum Name` with its variants (LLP 1196 D2b).
#[derive(Debug, Clone, PartialEq)]
pub struct EnumDecl {
    /// The enum's name.
    pub name: String,
    /// Variants in declaration order.
    pub variants: Vec<VariantDecl>,
    /// Where it was declared.
    pub span: Span,
}
/// One variant of a payload-bearing [`EnumDecl`].
#[derive(Debug, Clone, PartialEq)]
pub struct VariantDecl {
    /// The variant's name.
    pub name: String,
    /// Payload fields in declaration order (empty for a unit variant).
    pub fields: Vec<Field>,
    /// Where it was declared.
    pub span: Span,
}
/// Wire carrier for an opaque [`TypeExpr::Id`] (LLP 1196 D2a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdCarrier {
    /// String-carried identifier (`Id<T>` / `Id<T, string>`).
    String,
    /// Number-carried identifier (`Id<T, number>`).
    Number,
}
impl std::fmt::Display for IdCarrier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IdCarrier::String => write!(f, "string"),
            IdCarrier::Number => write!(f, "number"),
        }
    }
}
/// One shape field.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// Name.
    pub name: String,
    /// Type.
    pub ty: TypeExpr,
    /// Where.
    pub span: Span,
}
/// A written type: `number`, `string`, `bool`, a shape or enum name, `Id<T>`, `option<T>`, `T[]`.
#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    /// A finite string vocabulary, `enum<"a", "b">`.
    Enum(Vec<String>, Span),
    /// An opaque nominal identifier with an explicit wire carrier, `Id<T[, string|number]>`.
    Id(String, IdCarrier, Span),
    /// A named type: a primitive, shape, or payload enum.
    Named(String, Span),
    /// `option<T>`.
    Option(Box<TypeExpr>, Span),
    /// `T[]`.
    List(Box<TypeExpr>, Span),
    /// `T[N]`, a list of at most `N` items.
    BoundedList(Box<TypeExpr>, std::num::NonZeroU32, Span),
    /// A typed or legacy wildcard action reference: `None` is legacy bare `action`,
    /// `Some(vec![])` is explicit zero-arg `action()`, `Some(ts)` is `action(T1, T2)` (`LLP 1223.001` D1).
    Action(Option<Vec<TypeExpr>>, Span),
    /// Inferred resource shape when `as shape T` is omitted and resolved from `source` (`LLP 1223.001` D1).
    Infer(Span),
}
impl TypeExpr {
    /// Whether this type carries a finite string vocabulary.
    pub fn contains_enum(&self) -> bool {
        match self {
            Self::Enum(..) => true,
            Self::Option(t, _) | Self::List(t, _) | Self::BoundedList(t, _, _) => t.contains_enum(),
            Self::Action(Some(ps), _) => ps.iter().any(Self::contains_enum),
            Self::Action(None, _) | Self::Named(..) | Self::Id(..) | Self::Infer(_) => false,
        }
    }
    /// Where it was written.
    pub fn span(&self) -> Span {
        match self {
            TypeExpr::Enum(_, s)
            | TypeExpr::Id(_, _, s)
            | TypeExpr::Named(_, s)
            | TypeExpr::Option(_, s)
            | TypeExpr::List(_, s)
            | TypeExpr::BoundedList(_, _, s)
            | TypeExpr::Action(_, s)
            | TypeExpr::Infer(s) => *s,
        }
    }
}
/// A component.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Component {
    /// The name.
    pub name: String,
    /// `props` (empty for the root).
    pub props: Vec<Param>,
    /// `inject` declarations: typed names a use site does not pass — the
    /// nearest enclosing component's `provide` section fills them (LLP 1017
    /// P4a, LLP 1035.005.000 D9).
    pub injects: Vec<Param>,
    /// The `provide` section (LLP 1035.005.000 D9): each binding fills the
    /// same-named `inject` of every component used in this component's view,
    /// unless a nearer component's section provides it too. A bare name is
    /// `name = name`; the span is the name's.
    pub provides: Vec<Binding>,
    /// Whether the component declares `slot`: the nodes indented under a use
    /// of it fill its `children` node (LLP 1017 P4b).
    pub slot: bool,
    /// `state` declarations.
    pub states: Vec<Binding>,
    /// The states that say `persist` (LLP 1116 D5), in declaration order.
    pub persist: Vec<Persist>,
    /// `derive` declarations.
    pub derives: Vec<Binding>,
    /// `resource` declarations.
    pub resources: Vec<ResourceDecl>,
    /// `mutation` declarations (LLP 1016).
    pub mutations: Vec<MutationDecl>,
    /// `action` declarations.
    pub actions: Vec<Action>,
    /// `task` declarations.
    pub tasks: Vec<Task>,
    /// `sequence` declarations (LLP 1125 D2), the root's only.
    pub sequences: Vec<crate::sequence::Sequence>,
    /// `tool` lines (LLP 1111 D2), the root's only.
    pub tools: Vec<crate::tool::Tool>,
    /// Erased component-level `requires <expr>` preconditions (LLP 1196 D3b).
    pub requires: Vec<RequiresClause>,
    /// Properties declared directly beside/inside the component (LLP 1196 D3b).
    pub properties: Vec<PropertyDecl>,
    /// The view's top-level nodes.
    pub view: Vec<Node>,
    /// The `params` section and the component's identity (LLP 1121 D15).
    pub params: crate::params::Params,
    /// Its parts and the nodes named as them (LLP 1139 D2).
    pub anatomy: crate::anatomy::Anatomy,
    /// Its `members` lines (LLP 1091.002).
    pub members: crate::members::Members,
    /// Where.
    pub span: Span,
}
impl Component {
    /// Describe every required prop absent from a use, in declaration order.
    /// Called only after a missing argument is found; valid uses allocate nothing.
    pub fn missing_props_message(&self, args: &[Attr]) -> String {
        let missing = self
            .props
            .iter()
            .filter(|prop| !args.iter().any(|arg| arg.name == prop.name))
            .map(|prop| format!("`{}`", prop.name))
            .collect::<Vec<_>>()
            .join(", ");
        format!("`{}` needs {missing}", self.name)
    }
}
/// `state name = expr persist` (LLP 1116 D5): a root state the host keeps
/// across launches; the state's name, and where `persist` is written.
#[derive(Debug, Clone, PartialEq)]
pub struct Persist {
    /// The state's name.
    pub name: String,
    /// Where `persist` is written.
    pub span: Span,
}
impl Component {
    /// Whether the state `name` says `persist`.
    pub fn persists(&self, name: &str) -> bool {
        self.persist.iter().any(|p| p.name == name)
    }
}
/// `name = expr`.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    /// Name.
    pub name: String,
    /// Initializer or body.
    pub expr: Expr,
    /// Where.
    pub span: Span,
}
/// `resource name = source(args) [with context, …] as shape T [else source(args)]`,
/// or `resource name = source(args) for x in list [key=k] as shape T`.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceDecl {
    /// Name.
    pub name: String,
    /// The data source's name.
    pub source: String,
    /// Call arguments followed by request context expressions. Over a list,
    /// they read the element by [`ResourceEach::item`].
    pub args: Vec<Expr>,
    /// Number of call arguments when `with` is present; otherwise all
    /// arguments identify the answer. @ref LLP 1027.005 D6.
    pub identity: Option<usize>,
    /// The declared shape.
    pub shape: TypeExpr,
    /// `else source(args)` (LLP 1048.003 D6): what shows while the source
    /// hasn't answered.
    pub placeholder: Option<Placeholder>,
    /// `for x in list [key=k]`: one request for each element (LLP 1017.000
    /// P4c).
    pub each: Option<ResourceEach>,
    /// A bounded sequence of replies requested one page at a time.
    pub pages: Option<ResourcePages>,
    /// `transient` (LLP 1156.005 D4): its answer is never kept across
    /// launches.
    pub transient: bool,
    /// Keep this surface reader's last publication for launch.
    pub keep: bool,
    /// `when cond` (LLP 1161.002): asked only while `cond` holds.
    pub gate: Option<Expr>,
    /// Where.
    pub span: Span,
}
/// The cursor binder is private to the request. Only `page` and `prev` bind in `next`.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourcePages {
    /// Name of the optional cursor in the source arguments.
    pub cursor: String,
    /// Type of a continuation token, without its option wrapper.
    pub cursor_ty: TypeExpr,
    /// First parameter of `next`, bound to the reply.
    pub page: String,
    /// Declaration ranges of the reply and optional cursor parameters.
    pub params: Vec<Span>,
    /// Optional second parameter, bound to the cursor used for that request.
    pub prev: Option<String>,
    /// Returns the next token or `none` at the end of the sequence.
    pub next: Expr,
    /// Positive literal bound on the number of committed pages.
    pub max_pages: u32,
    /// Where `pages` is written.
    pub span: Span,
}
/// A resource's `for x in list [key=k]`: the element's name, the list, and
/// the key that identifies an element's request, the element itself when
/// none is written.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceEach {
    /// The element's name, which the arguments and the key read.
    pub item: String,
    /// The list, read in the root's scope.
    pub list: Expr,
    /// `key=`.
    pub key: Option<Expr>,
    /// Where `for` is written.
    pub span: Span,
}
/// A resource's placeholder: a source call, as a resource's value is (a
/// record comes from a source), whose arguments are values — it reads no
/// state, so the build answers it once for every launch.
#[derive(Debug, Clone, PartialEq)]
pub struct Placeholder {
    /// The data source's name.
    pub source: String,
    /// Argument expressions.
    pub args: Vec<Expr>,
    /// Where.
    pub span: Span,
}
/// `mutation name as shape T` (LLP 1016): an `option<T>` slot, `none` at
/// boot, that a `send` fills from an action.
#[derive(Debug, Clone, PartialEq)]
pub struct MutationDecl {
    /// Name.
    pub name: String,
    /// The reply's shape, `T`.
    pub shape: TypeExpr,
    /// How its sends overlap: the newest wins, they wait their turn
    /// (`queue`), or they run together (`parallel`).
    pub mode: MutationMode,
    /// `refreshes a, b`: resources the runner re-asks, forced, when a send
    /// to this mutation runs and when its reply lands (LLP 1054.000.000 D1).
    pub refreshes: Vec<(String, Span)>,
    /// `then action`: run after each answer lands (LLP 1016.001), and where.
    pub then: Option<(String, Span)>,
    /// Private action with the accepted failure as its only argument.
    pub failed: Option<(String, Span)>,
    /// Where.
    pub span: Span,
}
impl MutationDecl {
    /// Actions reachable from a send, whichever way it settles.
    pub fn continuations(&self) -> impl Iterator<Item = &(String, Span)> {
        self.then.iter().chain(&self.failed)
    }
}

/// How a mutation's sends overlap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MutationMode {
    /// A send forgets the one in flight: the newest wins (LLP 1016 §4).
    #[default]
    Newest,
    /// `queue`: one send in flight, later sends wait their turn in order
    /// (LLP 1092 D1, D2).
    Queue,
    /// `parallel`: every send is asked when it is made, and its reply
    /// lands whatever else is out (LLP 1161.000 D1, D2).
    Parallel,
}
/// A typed parameter (`props` entry or action parameter).
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// Name.
    pub name: String,
    /// Type, when written (action parameters may omit it).
    pub ty: Option<TypeExpr>,
    /// Where.
    pub span: Span,
}
/// `action name(params)` with optional erased `requires` clauses and a body of statements.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    /// Name.
    pub name: String,
    /// Parameters.
    pub params: Vec<Param>,
    /// Erased preconditions (`requires <expr>`, LLP 1196 D3b); compiles to nothing at runtime.
    pub requires: Vec<RequiresClause>,
    /// Statements.
    pub body: Vec<Stmt>,
    /// Where.
    pub span: Span,
}
/// One slot an action body assigns (`x = …`) or sends (`send m = …`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Effect<'a> {
    /// The state or mutation.
    pub target: &'a str,
    /// The statement.
    pub span: Span,
    /// `send`, not an assignment.
    pub send: bool,
    /// The outermost call it is made through (the callee, the call's
    /// span), when a called action makes it (LLP 1089 D5).
    pub call: Option<(&'a str, Span)>,
}
impl Action {
    /// Every slot the body assigns or sends, through every branch of its
    /// `if`s and `match`es, in statement order with repeats. An action's
    /// effects are inferred, never declared (LLP 1035.005.000 D1).
    ///
    /// A call's are its callee's, through every call it makes in turn (LLP
    /// 1089 D5): the union is the plan's write allowlist, which the VM holds
    /// every store and send to.
    pub fn effects(&self) -> Vec<Effect<'_>> {
        fn walk<'a>(stmts: &'a [Stmt], call: Option<(&'a str, Span)>, out: &mut Vec<Effect<'a>>) {
            for stmt in stmts {
                match stmt {
                    Stmt::Assign { target, span, .. } => out.push(Effect {
                        target,
                        span: *span,
                        send: false,
                        call,
                    }),
                    Stmt::Send { target, span, .. } => out.push(Effect {
                        target,
                        span: *span,
                        send: true,
                        call,
                    }),
                    Stmt::If {
                        then, otherwise, ..
                    } => {
                        walk(then, call, out);
                        walk(otherwise, call, out);
                    }
                    Stmt::Match { some, none, .. } => {
                        walk(&some.1, call, out);
                        walk(none, call, out);
                    }
                    Stmt::MatchArms { arms, .. } => {
                        for arm in arms {
                            walk(&arm.body, call, out);
                        }
                    }
                    Stmt::Call {
                        action, body, span, ..
                    } => walk(body, call.or(Some((action, *span))), out),
                    Stmt::Command { .. }
                    | Stmt::Refresh { .. }
                    | Stmt::More { .. }
                    | Stmt::Retry { .. }
                    | Stmt::Let { .. } => {}
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.body, None, &mut out);
        out
    }
}
/// A statement in an action body.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// `let name = expr` (LLP 1035.005.000 D2): an immutable local, read by
    /// the statements after it in its block and the blocks nested there.
    Let {
        /// The local.
        name: String,
        /// Its value, evaluated once where the statement stands.
        expr: Expr,
        /// The name.
        span: Span,
    },
    /// `slot = expr`.
    Assign {
        /// The slot.
        target: String,
        /// The value.
        expr: Expr,
        /// Where.
        span: Span,
    },
    /// `name(args)` — a command (capability call).
    Command {
        /// The capability.
        name: String,
        /// Arguments.
        args: Vec<Expr>,
        /// Where.
        span: Span,
    },
    /// `send target = source(args)` — the mutation's request (LLP 1016).
    Send {
        /// The mutation.
        target: String,
        /// The data source.
        source: String,
        /// Arguments.
        args: Vec<Expr>,
        /// Where.
        span: Span,
    },
    /// `refresh target` — re-request a resource with its current arguments.
    Refresh {
        /// The resource.
        target: String,
        /// Where.
        span: Span,
    },
    /// `more target` requests the next page of an idle resource.
    More {
        /// The paginated resource.
        target: String,
        /// Where.
        span: Span,
    },
    /// `retry target` repeats a failed resource request.
    Retry {
        /// The resource.
        target: String,
        /// Where.
        span: Span,
    },
    /// `if cond` … `else` … — a branch of statements (LLP 1017 P2).
    If {
        /// The condition, a bool.
        cond: Expr,
        /// When true.
        then: Vec<Stmt>,
        /// When false; may be empty.
        otherwise: Vec<Stmt>,
        /// Where.
        span: Span,
    },
    /// `match subject` with `case some(x)` and `case none` blocks of
    /// statements (LLP 1017 P2).
    Match {
        /// The option.
        subject: Expr,
        /// The bound name and the `some` block.
        some: (String, Vec<Stmt>),
        /// The `none` block.
        none: Vec<Stmt>,
        /// Where.
        span: Span,
    },
    /// Multi-arm exhaustive `match` over `Outcome`, tagged `enum`, or string-vocab `enum` (`LLP 1223.001` D1/D6).
    MatchArms {
        /// Subject expression.
        subject: Expr,
        /// Populated during normalization when matching an unshadowed `resource` or `mutation`.
        outcome: Option<Box<OutcomeSubject>>,
        /// Match arms in source order.
        arms: Vec<StmtMatchArm>,
        /// Where.
        span: Span,
    },
    /// A call of an action, expanded in place (LLP 1089 D2, D8): the
    /// callee's statements, run where the call stands in the caller's one
    /// commit, reading the state the action started with. The parser never
    /// makes one; expansion turns a `name(args)` statement naming an action
    /// of the same component, an `action` prop or an injected action into
    /// one ([`crate::inline::calls`]).
    Call {
        /// The callee: an action of the expanded root.
        action: String,
        /// The callee's whole argument list, in its parameters' order: a
        /// lifted callee's capture parameters, the arguments curried where
        /// the action was passed, then the call's own (the last
        /// `authored`).
        args: Vec<Expr>,
        /// The callee's statements, every name it binds renamed apart, its
        /// parameters first as `let`s of `args`. One block: its locals drop
        /// before the statement after the call.
        body: Vec<Stmt>,
        /// How many arguments the call itself writes.
        authored: usize,
        /// How many of the callee's own parameters were curried where it
        /// was passed (`close=dismiss("photo")`); 0 for a same-component call.
        curried: usize,
        /// The prop's or the `provide`'s binding (`go=move(id)`), for a
        /// prop or inject call.
        binding: Option<Span>,
        /// Where.
        span: Span,
    },
}

impl Stmt {
    pub(crate) fn rename_resource(&self, rename: impl FnOnce(&str) -> String) -> Self {
        let mut result = self.clone();
        match &mut result {
            Self::Refresh { target, .. }
            | Self::More { target, .. }
            | Self::Retry { target, .. } => {
                *target = rename(target);
            }
            _ => {}
        }
        result
    }

    /// The statement's span.
    pub fn span(&self) -> Span {
        match self {
            Stmt::Let { span, .. }
            | Stmt::Assign { span, .. }
            | Stmt::Command { span, .. }
            | Stmt::Send { span, .. }
            | Stmt::Refresh { span, .. }
            | Stmt::More { span, .. }
            | Stmt::Retry { span, .. }
            | Stmt::If { span, .. }
            | Stmt::Match { span, .. }
            | Stmt::MatchArms { span, .. }
            | Stmt::Call { span, .. } => *span,
        }
    }
}

/// `task name mount` (or `when cond [key=expr]`, or `key=expr`) with
/// `every(ms, action)`, `every(frame, action)`, `after(ms, action)` or keyed `change(action)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    /// Name.
    pub name: String,
    /// The timer or keyed change schedule.
    pub kind: TaskKind,
    /// `when cond`: the timer exists while `cond` holds (LLP 1092 D7);
    /// `None` for `mount` and for `key=` alone (`when true`).
    pub gate: Option<Expr>,
    /// `key=expr`: a new key restarts the timer or queues a change action, as a `for` key makes
    /// a new row (LLP 1092 D7).
    pub key: Option<Expr>,
    /// `(ms, action)` and the entry's span.
    pub timer: (Expr, String, Span),
    /// Named scheduling options, validated by lowering.
    pub options: Vec<(String, Expr, Span)>,
    /// Where.
    pub span: Span,
}

/// A task's schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    /// `every(ms, action)`: fires at boot+ms, then every ms.
    Every,
    /// `after(ms, action)`: fires once at boot+ms, then is spent.
    After,
    /// `every(frame, action)`: fires once per presented frame (LLP 1073);
    /// the timer's expression is a placeholder `0`.
    Frame,
    /// `change(action)`: once after activation or a changed key, without a delay.
    Change,
}

/// A view node.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// `tag positional attr=expr …` with children.
    Element {
        /// The tag.
        tag: String,
        /// Positional arguments (a `text` literal, for instance).
        positional: Vec<Expr>,
        /// Named attributes.
        attrs: Vec<Attr>,
        /// Children.
        children: Vec<Node>,
        /// Where.
        span: Span,
        /// The inliner's (LLP 1035.005 D3): the index into
        /// [`Expanded::instances`](crate::Expanded::instances) of the
        /// component instantiation this element was expanded in — the
        /// root's own elements are 0, a used component's are its use's;
        /// 0 as parsed. The development map and refusal diagnostics read it.
        instance: u32,
    },
    /// `Name(arg=expr, …)`, with the nodes indented under it filling the
    /// component's `slot` (LLP 1017 P4b).
    Use {
        /// The component.
        name: String,
        /// Named arguments.
        args: Vec<Attr>,
        /// The slot's fill; empty when nothing is indented under the use.
        children: Vec<Node>,
        /// Where.
        span: Span,
    },
    /// `children` — where a `slot` component's use puts the nodes indented
    /// under it (LLP 1017 P4b).
    Children {
        /// Where.
        span: Span,
    },
    /// `if cond … else …`. `tag` is the inliner's, as on `Each`: its
    /// arms own the state of the children used in them; 0 as parsed.
    When {
        /// The inliner's tag.
        tag: u32,
        /// Condition.
        cond: Expr,
        /// Then-branch.
        then: Vec<Node>,
        /// Else-branch (possibly empty).
        otherwise: Vec<Node>,
        /// Where.
        span: Span,
    },
    /// `for x in list key=expr`, or `for x, i in list key=expr` binding
    /// the item's position too (LLP 1062 D8). `tag` is the inliner's: unique
    /// per region (`for`, `if`, `match`) in the expanded root, so a
    /// lifted slot can name the region that owns it before regions exist
    /// (LLP 1017 P4c); 0 as parsed.
    Each {
        /// The inliner's tag.
        tag: u32,
        /// The item variable.
        var: String,
        /// The position variable, a number from 0, when named.
        index: Option<String>,
        /// The list.
        list: Expr,
        /// The key expression (may name `var`).
        key: Expr,
        /// Body.
        body: Vec<Node>,
        /// Where.
        span: Span,
    },
    /// `match subject` with `case some(x)` and `case none` arms; `tag` as
    /// on `When`.
    Match {
        /// The inliner's tag.
        tag: u32,
        /// The subject.
        subject: Expr,
        /// The bound name and body of `case some(x)`.
        some: (String, Vec<Node>),
        /// The body of `case none`.
        none: Vec<Node>,
        /// Where.
        span: Span,
    },
    /// Multi-arm exhaustive view `match` over `Outcome`, tagged `enum`, or string-vocab `enum` (`LLP 1223.001` D1/D6).
    MatchArms {
        /// The inliner's tag (arm `i` owns `Owner::Arm { tag, arm: i as u8 }`).
        tag: u32,
        /// Subject expression.
        subject: Expr,
        /// Populated during normalization when matching an unshadowed `resource` or `mutation`.
        outcome: Option<Box<OutcomeSubject>>,
        /// Match arms in source order.
        arms: Vec<ViewMatchArm>,
        /// Where.
        span: Span,
    },
    /// Explicit empty view branch (`empty`, `LLP 1223.001` D1).
    Empty(Span),
    /// Dev-only view-position typed hole (`?`, `LLP 1223.001` D1).
    Hole(Span),
    /// View-local `let name = value` scoped over trailing sibling nodes (`LLP 1223.001` D1/D5).
    Let {
        /// Local binder name.
        name: String,
        /// Bound value expression.
        value: Expr,
        /// Trailing sibling nodes in scope of `name`.
        body: Vec<Node>,
        /// Where.
        span: Span,
    },
    /// Lexical inherited style block `with style(...) { ... }` (`LLP 1223.001` D1/D2).
    WithStyle {
        /// Inherited/contextual style rows.
        attrs: Vec<Attr>,
        /// Child nodes inheriting these defaults.
        body: Vec<Node>,
        /// Where.
        span: Span,
    },
    /// `@section` child block (`@header`, `@sticky`, `@grid`, `@rows`, `@empty`, or named slot fill, `LLP 1223.001` D1).
    Section {
        /// Section name without leading `@`.
        name: String,
        /// Optional section attributes (e.g. `columns=2, gap=12px` on `@grid`).
        attrs: Vec<Attr>,
        /// Optional `when cond` guard.
        when: Option<Expr>,
        /// Section body nodes.
        body: Vec<Node>,
        /// Where.
        span: Span,
    },
    /// Component-body named slot placeholder `@name` (or default when `None`, `LLP 1223.001` D1).
    Slot {
        /// Named slot identifier without leading `@`.
        name: Option<String>,
        /// Where.
        span: Span,
    },
}

impl Node {
    /// Where.
    pub fn span(&self) -> Span {
        match self {
            Node::Element { span, .. }
            | Node::Use { span, .. }
            | Node::Children { span }
            | Node::When { span, .. }
            | Node::Each { span, .. }
            | Node::Match { span, .. }
            | Node::MatchArms { span, .. }
            | Node::Empty(span)
            | Node::Hole(span)
            | Node::Let { span, .. }
            | Node::WithStyle { span, .. }
            | Node::Section { span, .. }
            | Node::Slot { span, .. } => *span,
        }
    }
}

pub use crate::part::{part_attr, PLACEHOLDER_COLOR};

/// `name=expr`.
#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    /// Name.
    pub name: String,
    /// Value.
    pub value: Expr,
    /// Where.
    pub span: Span,
    /// Whether the author wrote it (LLP 1115.000 D2): the parser's are; a
    /// row the compiler adds to an element (a sheet's, an implied one) is not.
    pub written: bool,
}

/// A binary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Rem,
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `and` / `&&`
    And,
    /// `or` / `||`
    Or,
}

/// A unary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    /// `-`
    Neg,
    /// `not` / `!`
    Not,
}

/// An expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// A number literal.
    Number(f64, Span),
    /// A string literal.
    Str(String, Span),
    /// A template string: literal and expression parts in order.
    Template(Vec<TemplatePart>, Span),
    /// `true` / `false`.
    Bool(bool, Span),
    /// `none`.
    None(Span),
    /// `[a, b, c]`: a list of its items, which unify as the arms of `?:`
    /// do (LLP 1088 §9.1). `[]`'s element type comes from where it is
    /// written (the other arm of a `match` or `?:`, a declared `T[]`,
    /// a write into the state it initializes).
    List(Vec<Expr>, Span),
    /// `some(expr)`.
    Some(Box<Expr>, Span),
    /// A name.
    Ident(String, Span),
    /// `expr.field`.
    Member(Box<Expr>, String, Span),
    /// `base with { field: expr, ... }`: immutable nominal record update (`LLP 1249` D1).
    RecordUpdate {
        /// Base record expression (inferred as `Ty::Record(shape)`).
        base: Box<Expr>,
        /// Updated fields stored as `Expr::NamedArg(field, value, field_span)` in source order.
        fields: Vec<Expr>,
        /// Span anchored at `with`.
        span: Span,
    },
    /// `name(args)`.
    Call(String, Vec<Expr>, Span),
    /// An authored named surface argument.
    NamedArg(String, Box<Expr>, Span),
    /// A unary operation.
    Unary(UnOp, Box<Expr>, Span),
    /// A binary operation.
    Binary(BinOp, Box<Expr>, Box<Expr>, Span),
    /// `cond ? a : b`.
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>, Span),
    /// `match subject { case some(x) => a, case none => b }`.
    Match {
        /// Subject.
        subject: Box<Expr>,
        /// Bound name in the `some` arm.
        var: String,
        /// `some` arm.
        some: Box<Expr>,
        /// `none` arm.
        none: Box<Expr>,
        /// Where.
        span: Span,
    },
    /// Explicit ingress cast `parseId<Entity[, string|number]>(expr)` (LLP 1196 D2a).
    ParseId {
        /// Entity tag name.
        entity: String,
        /// Wire carrier.
        carrier: IdCarrier,
        /// Underlying raw value expression.
        expr: Box<Expr>,
        /// Where.
        span: Span,
    },
    /// Tagged enum constructor `Enum.Variant` or `Enum.Variant(args…)` (LLP 1196 D2b).
    EnumVariant {
        /// Enum type name.
        enum_name: String,
        /// Variant name.
        variant: String,
        /// Positional payload arguments (empty for a unit variant).
        args: Vec<Expr>,
        /// Where.
        span: Span,
    },
    /// Exhaustive `match subject { case Variant(a, b) => expr, … }` over a payload enum,
    /// string-vocab enum, or `Outcome` (LLP 1196 D2b, LLP 1223.001 D6).
    EnumMatch {
        /// Subject expression.
        subject: Box<Expr>,
        /// Populated during normalization when matching an unshadowed `resource` or `mutation`.
        outcome: Option<Box<OutcomeSubject>>,
        /// Match arms in source order.
        arms: Vec<EnumMatchArm>,
        /// Where.
        span: Span,
    },
    /// Dev-only typed hole `?` (`LLP 1223.001` D1).
    Hole(Span),
    /// First-class `expr is Ok|Pending|Failed|Idle` predicate (`LLP 1223.001` D1/D6).
    OutcomeIs {
        /// Subject expression.
        subject: Box<Expr>,
        /// Variant tested.
        variant: OutcomeVariant,
        /// Where.
        span: Span,
    },
    /// `(item, index) => body`: a callback, only ever the second argument
    /// of `map`, `filter` or `sortBy` (LLP 1017.003 D1, LLP 1116.016 §5). Its
    /// zero to two parameters are the item and its index.
    Arrow {
        /// Parameter names, in order.
        params: Vec<String>,
        /// The one expression it returns.
        body: Box<Expr>,
        /// Where.
        span: Span,
    },
    /// `value` evaluated once and bound to `name` in `body`. Compiler-only:
    /// no surface syntax spells it. Expansion introduces it so a child's
    /// derive read twice, or a `fn` call repeated, is computed and emitted
    /// once rather than copied into every place it is read.
    Let {
        /// The bound name.
        name: String,
        /// Evaluated first, once.
        value: Box<Expr>,
        /// Where `name` is in scope.
        body: Box<Expr>,
        /// Where.
        span: Span,
    },
    /// `value` as the declared type it fills. Compiler-only: no surface
    /// syntax spells it. Expansion wraps a use's argument that holds a
    /// `none` or a `[]` in the prop's declared type, so `C(o=none)` for
    /// `o: option<number>` is an `option<number>` wherever the child reads it.
    Typed(Box<Expr>, TypeExpr, Span),
}

/// One part of a template string.
#[derive(Debug, Clone, PartialEq)]
pub enum TemplatePart {
    /// Literal text.
    Text(String),
    /// `${expr}`.
    Expr(Expr),
}

impl Expr {
    pub(crate) fn expression_id(&self) -> Option<NonZeroU32> {
        match self {
            Self::Let { .. } | Self::Typed(..) => None,
            _ => self.site().expression,
        }
    }

    /// The existing token range used by diagnostics and source identities.
    pub fn span(&self) -> Span {
        self.site().token()
    }

    pub(crate) fn mark_expression(&mut self, id: NonZeroU32) {
        match self {
            Expr::Number(_, s)
            | Expr::Str(_, s)
            | Expr::Template(_, s)
            | Expr::Bool(_, s)
            | Expr::None(s)
            | Expr::List(_, s)
            | Expr::Some(_, s)
            | Expr::Ident(_, s)
            | Expr::Member(_, _, s)
            | Expr::RecordUpdate { span: s, .. }
            | Expr::Call(_, _, s)
            | Expr::NamedArg(_, _, s)
            | Expr::Unary(_, _, s)
            | Expr::Binary(_, _, _, s)
            | Expr::Ternary(_, _, _, s)
            | Expr::Match { span: s, .. }
            | Expr::ParseId { span: s, .. }
            | Expr::EnumVariant { span: s, .. }
            | Expr::EnumMatch { span: s, .. }
            | Expr::Hole(s)
            | Expr::OutcomeIs { span: s, .. }
            | Expr::Arrow { span: s, .. } => s.expression = Some(id),
            Expr::Let { .. } | Expr::Typed(..) => {
                unreachable!("the parser emits authored expressions")
            }
        }
    }

    fn site(&self) -> &Span {
        match self {
            Expr::Number(_, s)
            | Expr::Str(_, s)
            | Expr::Template(_, s)
            | Expr::Bool(_, s)
            | Expr::None(s)
            | Expr::List(_, s)
            | Expr::Some(_, s)
            | Expr::Ident(_, s)
            | Expr::Member(_, _, s)
            | Expr::RecordUpdate { span: s, .. }
            | Expr::Call(_, _, s)
            | Expr::NamedArg(_, _, s)
            | Expr::Unary(_, _, s)
            | Expr::Binary(_, _, _, s)
            | Expr::Ternary(_, _, _, s)
            | Expr::Match { span: s, .. }
            | Expr::ParseId { span: s, .. }
            | Expr::EnumVariant { span: s, .. }
            | Expr::EnumMatch { span: s, .. }
            | Expr::Hole(s)
            | Expr::OutcomeIs { span: s, .. }
            | Expr::Arrow { span: s, .. }
            | Expr::Let { span: s, .. }
            | Expr::Typed(_, _, s) => s,
        }
    }
}
