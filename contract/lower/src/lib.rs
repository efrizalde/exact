//! Lowering: the typed, analyzed AST → a plan.
//!
//! @ref LLP 1004 D2 (tables and bytecode, byte-identically, in the kernel's
//! vocabulary) / D4 (a `resource` names a source and its arguments) / D6
//! (the corpus compares canonical bytes)
//!
//! Input: the type-checked expansion, where every component use is replaced by the used
//! component's view with its props substituted by the use's argument
//! expressions and its bound names renamed apart, so the plan has one
//! component and no prop table — a child component is a view over its props
//! (LLP 1004 D3 as scoped by analysis). **Tables**: shapes, slots, derives,
//! resources, actions, timers, then the view as nodes, regions, arms,
//! bindings, and handlers through the tag/attribute table ([`tags`]).
//! **Code**: every expression through one assembler ([`expr`]).
//!
//! Row order is source order everywhere, so two compilations of one source
//! are byte-identical.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod a11y_merge;
mod action_bodies;
mod alert_parts;
pub mod anatomy;
mod asserts;
pub use asserts::{compile_assert_plan, compile_route_pages_plan, AssertItem, RoutePagesItem};
mod atoms;
mod attrs;
mod box_transform;
mod bundled;
pub use bundled::image_svg_paths;
mod buttons;
mod cells;
mod chrome;
mod class;
mod collection;
mod components;
mod components_admit;
mod components_census;
pub use components_census::{ComponentCensus, FramingCensus, FramingStage};
mod components_frames;
mod components_svg_tint;
pub use collection::check_collection_port;
mod color_profile;
mod contain;
mod containment;
mod control_roles;
pub mod controls;
pub mod cx;
pub use cx::{LowerCapture, LowerOptions, StopMode};
pub mod dataset;
mod decorations;
mod disabled_look;
pub mod editor_grammar;
mod edits;
mod entry;
pub mod part_colors;
pub use entry::{
    lower, lower_admitted, lower_admitted_with_options, lower_all, lower_all_inline,
    lower_all_with_options, lower_at_tier, lower_inline, lower_with_collection_port,
    lower_with_collection_port_captured, lower_with_collection_port_finalizing_account,
    lower_with_collection_port_mapped, ComponentTier, LoweredPlan,
};
mod error;
pub mod expr;
mod fetches;
pub use fetches::{header_secrets, send_using};
mod fields;
mod font_axes;
mod fonts;
pub mod formats;
mod frames;
mod grouped;
mod handlers;
mod headings;
mod icon_svg;
pub mod icons;
mod identity;
mod images;
mod intersect;
mod keyframes;
mod lint;
mod live_time;
mod match_view;
mod media;
mod menu_rows;
mod menus;
mod metrics;
mod module_sources;
pub mod motion;
mod native;
mod native_typed;
mod nodes;
mod origin;
mod overflow;
mod pages;
pub mod params;
mod popover_surface;
mod resource_args;
mod roles;
mod root_names;
mod routes;
mod row_look;
mod scale;
mod scroll_bounds;
mod selection;
mod shape_types;
mod sharing;
mod shorthands;
mod sites;
mod sounds;
mod spelling;
mod states;
mod static_data;
mod stmts;
mod strings;
mod style_hosts;
pub mod style_names;
mod surface_signatures;
pub use surface_signatures::SurfaceType;
mod svg;
mod swipe_rows;
mod symbols;
mod tables;
mod tagged_enums;
pub mod tags;
pub mod termination;
mod theme;
mod timers;
mod tips;
mod tools;
mod type_tokens;
mod values;
pub mod var_tokens;
pub mod warning_rank;
pub use shorthands::style_values;
pub mod vocab;
mod warnings;
pub use class::rows as style_class_rows;
pub use dataset::{data_words, hatch_words};
pub(crate) use error::{err, err_one, next_local, operand};
pub use error::{LowerError, OPERAND_LIMIT};
pub use fields::Profile;
pub use identity::compiler_identity;
use lint::unknown_tag;
pub use lint::{lint, lint_unused, lint_unused_with_views, lint_with_views};
pub use native::{is_module_tag, module_tags, names_tokens_outside_views};
pub use native_typed::{DeclaredView, EVENT_MARKER};
pub use selection::{AttributeArms, Selection};
pub use sites::{ButtonSite, CaptureSites, Declared, NodeSite, Origin, Sites, Written};
pub use states::PRESS_OPACITY_TO;
pub use swipe_rows::expand_row_deletes;
pub use theme::{lint_folding, vocab as forma_vocab};

/// The base scale's names.
pub const BASE_SCALE: [&str; 9] = theme::packages::BASE;

/// A line of a design joined with its packages' (LLP 1121 D11): the
/// package design's index and its line in that file; none for the app's.
pub fn package_line(line: u32) -> Option<(usize, u32)> {
    theme::packages::band(line)
}

/// `design` (the app's, or none) with its packages' designs' tokens joined,
/// as the build folds them (LLP 1121 D11); what it refuses of them is the
/// build's to say.
pub fn with_package_designs(
    design: Option<exact_forma::Design>,
    packages: &[contract_syntax::DesignSource],
) -> Option<exact_forma::Design> {
    theme::packages::merge(design, packages).0
}

/// [`with_package_designs`], and what the build refuses of the packages'
/// designs before the fold (each at its line in its file).
pub fn join_package_designs(
    design: Option<exact_forma::Design>,
    packages: &[contract_syntax::DesignSource],
) -> (Option<exact_forma::Design>, Vec<LowerError>) {
    theme::packages::merge(design, packages)
}
/// What the build refuses of a folded joined design's package tokens: a
/// name, a pair or a dial that isn't theirs to name (LLP 1121 D11).
pub fn package_references(
    folding: &exact_forma::Folding,
    packages: &[contract_syntax::DesignSource],
    all: &[params::ParamToken],
    identities: &[String],
) -> Vec<LowerError> {
    theme::packages::references(folding, packages, all, identities)
}
pub use termination::{
    termination_bounds, Assumptions, Bound, Input, Inputs, Site, SiteBound, LIST_STEP_LIMIT,
};
/// Package `band`'s `line` as a joined design numbers it, and a message's
/// `line N` in a band as its file's line (LLP 1121 D11).
pub use theme::packages::{banded as package_band_line, unband as package_unband};
/// What a design is checked against (LLP 1121 D2): the schema's roles.
pub use theme::retained::DesignScan;
pub use theme::rows;
pub use warnings::{warnings, MAX_WARNINGS};

use contract_syntax::{Attr, Expr, File, FnDecl, Node, Owner, Span};
use contract_types::{Ref, Scope, Ty, Types};
use exact_kernel_style::{NodeType, StyleId};
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::{
    ArmsId, BindingKind, BindingsRow, Code, EventKind, NodesId, Plan, StacksId, TypeKind, TypesId,
    Value,
};
use std::collections::BTreeMap;
use std::path::Path;

/// A row the compiler implies, which no author wrote (LLP 1115.000 D2): a
/// tag's fixed row, a heading's style, a sheet's row, one derived from
/// another. Whether a row is written is said where it is emitted, never
/// worked out afterwards: an attribute's row takes [`Attr::written`].
pub(crate) const IMPLIED: bool = false;

/// A style row, `written` when its author wrote it on this node.
pub(crate) fn style_row(id: StyleId, expr: Code, written: bool) -> BindingsRow {
    let (kind, id) = (BindingKind::Style, id as u16);
    BindingsRow {
        kind,
        id,
        expr,
        written,
    }
}

/// A prop row, `written` as a style row is.
pub(crate) fn prop_row(id: exact_kernel_style::PropId, expr: Code, written: bool) -> BindingsRow {
    let (kind, id) = (BindingKind::Prop, id as u16);
    BindingsRow {
        kind,
        id,
        expr,
        written,
    }
}

pub(crate) struct Lowerer<'a> {
    authored_choices: Option<selection::Authored<'a>>,
    pub b: PlanBuilder,
    window_margin_themes: std::cell::OnceCell<Vec<exact_kernel_style::style::theme::Table>>,
    margin_values: &'a BTreeMap<Span, (Span, Box<str>)>,
    pub theme: Vec<theme::ThemeEntry>,
    inherited_dials: Vec<(String, exact_forma::Kind)>,
    sites: Option<Sites>,
    origin: Option<&'a mut origin::OriginState>,
    text_styles: Option<&'a mut warnings::TextStyles>,
    pub types: &'a Types,
    sharing: sharing::Sharing<'a>,
    pub root: &'a contract_syntax::Component,
    /// Check keyed targets before repeated views become component calls.
    reveal_view: &'a [Node],
    pub canvas_targets: std::collections::BTreeSet<String>,
    pub ty_ids: BTreeMap<String, TypesId>,
    pub slots: Vec<exact_plan::SlotsId>,
    pub derives: Vec<exact_plan::DerivesId>,
    /// Lazily materialized root constant derives `@data_<name>` (`LLP 1234` D4).
    pub(crate) static_data_derives: BTreeMap<String, exact_plan::DerivesId>,
    /// True only while lowering early root `state` initializers (`owner == None && !late`),
    /// where `data` bindings emit inline bytecode instead of `LoadDerive` (`LLP 1234` D4).
    pub(crate) in_early_root_slot_init: bool,
    pub resources: Vec<exact_plan::ResourcesId>,
    pub mutations: Vec<exact_plan::MutationsId>,
    /// Each mutation's `option<T>` slot, by mutation index.
    pub mutation_slots: Vec<exact_plan::SlotsId>,
    /// The root's states (`Ok`) and mutations (`Err`) by name ([`root_names`]).
    pub(crate) slot_names: std::collections::HashMap<&'a str, Result<usize, usize>>,
    pub(crate) action_names: std::collections::HashMap<&'a str, usize>,
    pub(crate) mutation_names: std::collections::HashMap<&'a str, usize>,
    pub(crate) source_params: BTreeMap<String, Vec<Ty>>,
    /// Each declared source whose request names a kept secret, with the first it names: a
    /// resource of one cannot say `keep` (LLP 1162.000 D2).
    pub(crate) source_secrets: BTreeMap<String, String>,
    pub actions: Vec<exact_plan::ActionsId>,
    /// The file's `style` declarations, by name (LLP 1017 P6).
    pub styles: BTreeMap<String, Vec<Attr>>,
    omitted_styles: BTreeMap<String, Vec<Attr>>,
    /// Literal decoration rows and the aliases visible to each source file.
    pub decorations: BTreeMap<String, serde_json::Value>,
    pub decoration_scopes: BTreeMap<u32, Vec<(String, String)>>,
    /// The `atom` declarations by name, and the aliases each source file sees
    /// (LLP 1045.000 D3).
    pub(crate) atoms: BTreeMap<String, atoms::Declared>,
    pub atom_scopes: BTreeMap<u32, Vec<(String, String)>>,
    /// The `keyframes` declarations, by name, with what each animates (LLP 1055 D5).
    pub keyframes: BTreeMap<String, Vec<exact_motion::Property>>,
    /// The file's `fn` declarations, by name, expanded inline at each call
    /// (LLP 1017 P5), each with its body's repeated calls bound once.
    pub fns: BTreeMap<&'a str, (&'a FnDecl, &'a Expr)>,
    /// The arm each region arm lowered to, by the inliner's tag and arm
    /// index, with the scope in force inside it: what a lifted child state
    /// owned by that arm is initialized in (LLP 1017 P4c).
    pub arm_scopes: BTreeMap<(u32, u8), (exact_plan::ArmsId, Scope)>,
    /// The arms that own a lifted state, resource or mutation (`grouped::declaration_arms`).
    declaration_arms: std::collections::HashSet<(u32, u8)>,
    /// Rows `var_tokens::carry` rewrote by this design's token names.
    carried_rows: &'a [Attr],
    /// Every generic and declared family name to its stack id.
    pub font_stacks: BTreeMap<String, StacksId>,
    /// Declared families, for the literal weight/style synthesis diagnostic.
    declared_fonts: BTreeMap<String, DeclaredFont>,
    /// Each font file whose faces' weights `declare_fonts` read from it, as
    /// it was then (the design server's write check, `theme::rows`).
    font_files: Vec<theme::rows::FontFile>,
    /// Inline `fn` expansion depth and work budget (the type pass refuses a
    /// cycle).
    pub fn_budget: expr::FnBudget,
    /// Tags' fixed row values already built (`Lowerer::fixed`).
    fixed: BTreeMap<(bool, &'static str), Code>,
    /// Refusals so far: an element or attribute that fails is recorded and
    /// its siblings are lowered anyway.
    errors: Vec<LowerError>,
    /// The locale slot, once a `t` call made it (LLP 1060 D4).
    locale: Option<exact_plan::SlotsId>,
    /// A command-only catalog gets its slot after lowering the action bodies.
    sets_locale: bool,
    /// The format locale's slot, once the first localized formatter's call
    /// decided it: `Some(None)` when no table formats otherwise than `en`
    /// (LLP 1054.000.003 D6).
    format: Option<Option<exact_plan::SlotsId>>,
    /// Only keys read by runtime `t` calls enter the locale tables.
    texts_used: std::collections::BTreeSet<String>,
    /// The surface the plan is for: a terminal entry's block link is not tinted.
    profile: Profile,
    /// Each native button named as a part with the `control` group (LLP
    /// 1139 D6), by its node's span: one lowering draws as a bare box is
    /// refused where it is lowered, in its instance's context.
    pub(crate) control_parts: Vec<anatomy::ControlPart>,
    /// Each library `button` with a control's role, refused where it is drawn
    /// as a bare box (LLP 1139 D6).
    pub(crate) library_buttons: Vec<LowerError>,
    /// Each node named as a part, by its span, with the part's name: the
    /// source map's (LLP 1139 D5).
    pub(crate) part_names: Vec<(Span, String)>,
    /// Each element of an exported library component's own view, by its
    /// span, with the component's identity: the source map's (LLP 1139 D5).
    pub(crate) library_nodes: Vec<(Span, String)>,
    /// How many `svg` elements enclose the node being lowered: `text`
    /// inside one is SVG text, outside a box (LLP 1055.000 D11).
    pub(crate) svg_depth: u32,
    /// The node's parent is a `div` (`view`, `column`, `row`) in a `dl`: one of its groups.
    pub(crate) in_dl_group: bool,
    /// The element whose attributes are lowered has element children, which
    /// inherit its text rows (stage 6 C: no type token that varies there).
    pub(crate) element_children: bool,
    /// How many element levels below the node being lowered a list's rows
    /// are: 1 says it is one (LLP 1121 D8, `ElementStep::rows`).
    pub(crate) row_depth: u8,
    /// Whether the enclosing element contains its exclusions (LLP 1043.000).
    parent_positioned: bool,
    /// The element whose children are being lowered, through any region arms between (an arm's root has no plan
    /// parent): the node a site is placed under, as a page's tree has it (`NodeSite::parent`, stage 15 D3).
    site_parent: Option<u32>,
    /// Enclosing compiled-once `slot` host instances (`Sites::instances` indices, outermost first)
    /// while lowering a `component_use_frames.slot_arm` fill.
    site_slot_hosts: Vec<u32>,
    parent_bounded_column: bool,
    parent_stacks: bool,
    parent_horizontal_flex: Option<bool>,
    /// Where a native button may not be, from the nearest ancestor that says.
    pub(crate) button_context: Option<&'static str>,
    /// Which menu container, if any, supplies the element being lowered as a row.
    pub(crate) menu_parent: Option<menu_rows::Parent>,
    /// Where the element being lowered sits relative to a navigation root.
    nav_place: routes::NavPlace,
    /// Declarative `routes` metadata for implicit navigation IR synthesis (LLP 1212 D2/D3).
    declared_routes: Option<routes::DeclaredRoutesMeta>,
    /// Active stack loop entry variable when lowering direct children of `for e in stack(nav)`.
    route_entry_var: Option<String>,
    /// Active route arm name when lowering `if e.name == "<route>"` inside a route stack loop.
    route_arm_name: Option<String>,
    host_transforms: std::collections::BTreeSet<(Span, u32)>,
    pub(crate) inherited_styles: Vec<Vec<Attr>>,
    pub(crate) components: components::Compiled<'a>,
    pub(crate) cx: cx::LowerCx,
}

#[derive(Debug, Clone, PartialEq)]
struct DeclaredFont {
    stack: StacksId,
    /// Each face's heaviest weight (a variable face's range reaches it) and
    /// whether it is italic.
    faces: Vec<(u16, bool)>,
}

#[derive(Debug, Clone)]
struct FontUse<F = DeclaredFont> {
    font: F,
    /// `None` when `font-style` computes and the compiler cannot inspect it.
    italic: Option<bool>,
}

/// At most this many refusals from one lowering.
pub const MAX_REFUSALS: usize = 20;

impl From<LowerError> for Vec<LowerError> {
    fn from(e: LowerError) -> Self {
        vec![e]
    }
}

#[rustfmt::skip] // Keep cfg-only hooks from moving linked panic locations.
#[allow(clippy::too_many_arguments)]
fn lower_with_sites(
    file: &File,
    types: &contract_types::Types,
    full_ex: &contract_syntax::Expanded,
    carried_rows: &[Attr],
    (asset_root, targets): (Option<&Path>, Vec<icons::Target>),
    capture: CaptureSites,
    profile: Profile,
    text_styles: Option<&mut warnings::TextStyles>,
    origin: Option<&mut origin::Origin<'_>>,
    selective: Option<&components::Prepared>,
    cx: &mut cx::LowerCx,
    #[cfg(test)] svg_meter: Option<&mut sharing::SvgFold>,
    #[cfg(test)] sharing_meter: Option<&mut sharing::SharingMeter>,
) -> Result<(Plan, Option<Sites>), Vec<LowerError>> {
    let ex = selective.map_or(full_ex, |p| &p.expanded);
    let root = &ex.root;
    let types = selective.and_then(|p| p.types.as_ref()).unwrap_or(types);
    let is_fn = |name: &str| file.fns.iter().any(|f| f.name == name);
    let shared: Vec<Expr> = file
        .fns
        .iter()
        .map(|f| contract_syntax::share_calls(&f.body, &is_fn))
        .collect();
    let mut l = Lowerer {
        authored_choices: (capture == CaptureSites::Selection).then(|| selection::Authored::new(file)),
        b: PlanBuilder::new(exact_kernel_style::SCHEMA_DIGEST, compiler_identity()),
        window_margin_themes: std::cell::OnceCell::new(),
        margin_values: &file.names.margin_values,
        theme: Vec::new(),
        inherited_dials: Vec::new(),
        sites: capture.is_mapped().then(|| Sites::declared(file, ex, capture)),
        text_styles,
        origin: origin.map(|origin| &mut origin.state),
        types,
        sharing: sharing::Sharing::new(ex),
        root,
        reveal_view: &full_ex.root.view,
        canvas_targets: file
            .components
            .iter()
            .flat_map(|c| stmts::canvas_targets(&c.view))
            .collect(),
        ty_ids: BTreeMap::new(),
        slots: Vec::new(),
        derives: Vec::new(),
        static_data_derives: BTreeMap::new(),
        in_early_root_slot_init: false,
        resources: Vec::new(),
        mutations: Vec::new(),
        mutation_slots: Vec::new(),
        slot_names: root_names::slots(root),
        action_names: root_names::first(root.actions.iter().map(|a| a.name.as_str())),
        mutation_names: root_names::first(root.mutations.iter().map(|m| m.name.as_str())),
        source_params: BTreeMap::new(),
        source_secrets: BTreeMap::new(),
        actions: Vec::new(),
        styles: BTreeMap::new(),
        omitted_styles: BTreeMap::new(),
        decorations: BTreeMap::new(),
        decoration_scopes: file.decoration_scopes.clone(),
        atoms: BTreeMap::new(),
        atom_scopes: file.atom_scopes.clone(),
        keyframes: BTreeMap::new(),
        fns: file
            .fns
            .iter()
            .zip(&shared)
            .map(|(f, body)| (f.name.as_str(), (f, body)))
            .collect(),
        fn_budget: expr::FnBudget::default(),
        svg_depth: 0,
        in_dl_group: false,
        element_children: false,
        row_depth: 0,
        parent_positioned: true,
        site_parent: None,
        site_slot_hosts: Vec::new(),
        parent_bounded_column: false,
        parent_stacks: true,
        parent_horizontal_flex: Some(false),
        button_context: None,
        menu_parent: None,
        nav_place: Default::default(),
        declared_routes: routes::DeclaredRoutesMeta::from_file(file),
        route_entry_var: None,
        route_arm_name: None,
        host_transforms: Default::default(),
        inherited_styles: Vec::new(),
        arm_scopes: BTreeMap::new(),
        declaration_arms: grouped::declaration_arms(ex),
        carried_rows,
        font_stacks: BTreeMap::new(),
        declared_fonts: BTreeMap::new(),
        font_files: Vec::new(),
        fixed: BTreeMap::new(),
        errors: Vec::new(),
        locale: None,
        sets_locale: false,
        format: None,
        texts_used: Default::default(),
        profile,
        control_parts: Vec::new(),
        library_buttons: Vec::new(),
        part_names: Vec::new(),
        library_nodes: Vec::new(),
        components: components::Compiled::default(),
        cx: std::mem::take(cx),
    };
    // A refusal that stops lowering is said after those collected before it
    // (a refused token, then a statement no plan can hold), never in their
    // place.
    #[cfg(test)] if let Some(meter) = &svg_meter { l.sharing.svg_fold.clone_seed = meter.clone_seed; }
    #[cfg(test)] if let Some(meter) = &sharing_meter {
        l.sharing.meter.global_bucket_seed = meter.global_bucket_seed;
        l.sharing.meter.wrong_sibling_seed = meter.wrong_sibling_seed;
    }
    let lowered = lower_body(
        &mut l,
        (file, types, full_ex),
        ex,
        selective,
        (asset_root, targets),
    );
    #[cfg(test)] if let Some(meter) = svg_meter { *meter = std::mem::take(&mut l.sharing.svg_fold); }
    #[cfg(test)] if let Some(meter) = sharing_meter { *meter = std::mem::take(&mut l.sharing.meter); }
    *cx = std::mem::take(&mut l.cx);
    match lowered {
        Ok(()) => {
            let mut plan = std::mem::take(&mut l.b).finish().map_err(|e| LowerError {
                id: "lower-invalid-plan",
                message: format!("{e:?}"),
                span: root.span,
            })?;
            module_sources::mark_compiled_effects(&mut plan, &types.components[0].sources);
            // LLP 1101.003 D9: the plan says which medium it was written for.
            plan.surface = match profile {
                Profile::Terminal => "terminal",
                Profile::Web => "gui",
            }
            .into();
            l.selection_program(&plan, file)?;
            if let Some(sites) = &l.sites { sites.check_regions(plan.regions.len(), root.span)?; }
            Ok((plan, l.sites))
        }
        Err(fatal) => Err(error::merge_refusals(
            std::mem::take(&mut l.errors),
            fatal,
            MAX_REFUSALS,
        )),
    }
}

/// [`lower_with_sites`]'s declarations, bodies and view into `l`, for its
/// plan: a refusal of its own as `Err`, those collected left in `l.errors`
/// (an empty `Err` when only those stop it).
fn lower_body<'a>(
    l: &mut Lowerer<'a>,
    (file, types, full_ex): (
        &'a File,
        &'a contract_types::Types,
        &'a contract_syntax::Expanded,
    ),
    ex: &'a contract_syntax::Expanded,
    compiled: Option<&'a components::Prepared>,
    (asset_root, targets): (Option<&Path>, Vec<icons::Target>),
) -> Result<(), Vec<LowerError>> {
    let root = &ex.root;
    let root_types = &types.components[0];
    l.declare_fonts(file, asset_root)?;
    l.declare_sounds(file, asset_root)?;
    // Bound before any style is parsed, the profiles first: an entry may be
    // a profile's colour.
    let _profiles = l.declare_color_profiles(file);
    let _theme = l.declare_theme(
        file,
        &full_ex.root,
        names_tokens_outside_views(file, root_types),
        asset_root,
        targets,
    );
    // The design server's build: what it reads is known (`StopMode::RetentionOnly`).
    if l.cx.stops_at_retention() {
        return Err(Vec::new());
    }
    if l.cx.stops_at_refusal() && !l.errors.is_empty() {
        return Err(Vec::new());
    }
    l.declare_decorations(file)?;
    l.declare_atoms(file)?;
    // Styles: rows only, literal only (the parser holds the second), by name.
    l.declare_styles(file);
    // Each component's parts and the rows its classes bring them (LLP 1139 D2).
    l.check_anatomy(file);
    let refused = l.declare_keyframes(file);
    l.errors.extend(refused);
    l.declare_shapes(file)?;
    l.declare_origin()?;
    // Ids for every declaration before any body, so bodies may reference any
    // of them; each starts with the one placeholder body its own replaces.
    let placeholder = l.b.constant(&Value::Unit);
    for (i, s) in root.states.iter().enumerate() {
        let ty = l.ty_id(&root_types.slots[i])?;
        let id = l.b.slot(&s.name, ty, placeholder);
        l.b.set_slot_persist(id, root.persists(&s.name));
        l.slots.push(id);
    }
    l.declare_routes(file);
    for (i, d) in root.derives.iter().enumerate() {
        let ty = l.ty_id(&root_types.derives[i])?;
        let id = l.b.derive(&d.name, ty, placeholder);
        l.derives.push(id);
    }
    for (i, r) in root.resources.iter().enumerate() {
        let ty = l.ty_id(&root_types.resources[i])?;
        let id = l.b.resource(&r.name, &r.source, &[], ty, None);
        if r.transient {
            l.b.set_resource_transient(id);
        }
        l.resources.push(id);
    }
    l.declare_module_sources(file, root_types, &full_ex.root.view)?;
    // A mutation is a slot of `option<T>`, `none` at boot, plus its row.
    for (i, m) in root.mutations.iter().enumerate() {
        let t = l.ty_id(&root_types.mutations[i])?;
        let ot = l.b.option(t);
        let init = l.b.constant(&Value::Option(None));
        let slot = l.b.slot(&m.name, ot, init);
        let id = l.b.mutation(&m.name, slot, t);
        l.mutation_slots.push(slot);
        l.mutations.push(id);
        // @ref LLP 1054.000.000 D1 — the type check named only resources.
        let refreshes: Vec<_> = m
            .refreshes
            .iter()
            .map(|(name, _)| {
                l.resources[root.resources.iter().position(|r| &r.name == name).unwrap()]
            })
            .collect();
        if !refreshes.is_empty() {
            l.b.mutation_refreshes(id, &refreshes);
        }
    }
    for (i, a) in root.actions.iter().enumerate() {
        let params: Vec<(String, TypesId)> = a
            .params
            .iter()
            .enumerate()
            .map(|(pi, p)| Ok((p.name.clone(), l.ty_id(&root_types.actions[i][pi])?)))
            .collect::<Result<_, LowerError>>()?;
        let params_ref: Vec<(&str, TypesId)> =
            params.iter().map(|(n, t)| (n.as_str(), *t)).collect();
        // @ref LLP 1035.005.000 D1 — the VM's allowlist is exactly what the
        // body assigns or sends through every branch, in slot order.
        let mut writes: Vec<_> = a.effects().iter().map(|e| l.slot_named(e.target)).collect();
        l.local_write(&a.body, &mut writes);
        writes.sort_unstable_by_key(|slot| slot.0);
        writes.dedup();
        let id = l.b.action(&a.name, &params_ref, &writes, placeholder);
        l.actions.push(id);
    }
    // Bodies.
    let scope = types.component_scope(root, root_types);
    l.sharing.root_scope = scope.clone();
    for (i, s) in root.states.iter().enumerate() {
        if ex.owners[i] == Owner::Root && !(i == 0 && file.routes.is_some()) {
            l.in_early_root_slot_init = true;
            let code = l.expr_code(&s.expr, &scope, 0);
            l.in_early_root_slot_init = false;
            l.b.set_slot_init(l.slots[i], code?);
        }
    }
    for (i, d) in root.derives.iter().enumerate() {
        let code = l.expr_code(&d.expr, &scope, 0)?;
        l.b.set_derive_body(l.derives[i], code);
    }
    let has_account_partition = file.collections().iter().any(|c| c.partition.is_some());
    l.resource_args(root, &scope, &ex.owned, has_account_partition)?;
    // @ref LLP 1048.003 D6 — a declared placeholder is a row of its own,
    // after every authored row; its arguments read no state.
    for (i, r) in root.resources.iter().enumerate() {
        let Some(p) = &r.placeholder else { continue };
        // @ref LLP 1054.000.002 D3 — `empty(…)` rides the resource's row.
        if p.source == contract_types::placeholder::EMPTY {
            let value = contract_types::placeholder::materialize(
                &root_types.resources[i],
                &p.args,
                &l.types.shapes,
                &r.name,
                p.span,
            )
            .map_err(|errors| LowerError {
                id: errors[0].id,
                message: errors[0].message.clone(),
                span: errors[0].span,
            })?;
            l.b.set_resource_placeholder_value(l.resources[i], &value);
            continue;
        }
        let ty = l.ty_id(&root_types.resources[i])?;
        let mut args = Vec::new();
        for a in &p.args {
            args.push(l.expr_code(a, &Scope::default(), 0)?);
        }
        let row =
            l.b.resource(&format!("{}#else", r.name), &p.source, &[], ty, None);
        let range = l.b.args(&args);
        l.b.set_resource_args(row, range);
        l.b.set_resource_placeholder(l.resources[i], row);
    }
    l.compile_route_guards(file, &scope)?;
    for (i, a) in root.actions.iter().enumerate() {
        let mut inner = scope.clone();
        let mut params = Vec::with_capacity(a.params.len());
        for (pi, p) in a.params.iter().enumerate() {
            let at: u16 = operand(pi, p.span, |most| {
                format!("parameter `{}` is number {pi} of action `{}`, past {most}, the last an instruction reads: pass a record instead", p.name, a.name)
            })?;
            let ty = root_types.actions[i][pi].clone();
            params.push((p.name.clone(), Ref::Param(u32::from(at)), ty));
        }
        inner.push(params);
        l.action_body(l.actions[i], &a.body, &inner)?;
    }
    for (i, m) in root.mutations.iter().enumerate() {
        let mode = match m.mode {
            contract_syntax::MutationMode::Newest => exact_plan::MutationMode::Newest,
            contract_syntax::MutationMode::Queue => exact_plan::MutationMode::Queue,
            contract_syntax::MutationMode::Parallel => exact_plan::MutationMode::Parallel,
        };
        l.b.set_mutation_mode(l.mutations[i], mode);
        if let Some((name, _)) = &m.then {
            let action = l.actions[l.action_names[name.as_str()]];
            l.b.set_mutation_then(l.mutations[i], action);
        }
        if let Some((name, _)) = &m.failed {
            let action = l.actions[l.action_names[name.as_str()]];
            l.b.set_mutation_failure(l.mutations[i], action);
        }
    }
    // Each module event the root hears, and the action it runs (LLP 1133.004 D6).
    for m in &file.modules {
        let Some(name) = &m.handler else { continue };
        let Some(&i) = l.action_names.get(name.as_str()) else {
            continue;
        };
        l.b.module_event(
            (&m.extension, &m.package),
            &m.declared,
            l.actions[i],
            &m.raised,
            m.hold,
            m.budget,
        );
    }
    l.tools(file)?;
    l.timers(&root.tasks, &scope)?;
    l.sequences(&root.sequences, &scope)?;
    // The view, inlined (by `expand`, above).
    let view = &root.view;
    if view.is_empty() {
        return Err(err_one(
            "lower-one-root",
            "the view is empty: the root view is exactly one node",
            root.span,
        ));
    }
    // Peel transparent lexical wrappers (`Node::Let`, `Node::WithStyle`) that emit no DOM/Plan
    // wrapper node when verifying the single-element root invariant (`LLP 1223.001` D2/D5).
    let mut root_view = view;
    while root_view.len() == 1 {
        match &root_view[0] {
            Node::Let { body, .. } | Node::WithStyle { body, .. } => root_view = body,
            _ => break,
        }
    }
    if root_view.len() != 1 {
        // LLP 1116.018: a message that names no edit lets a repair regroup
        // the screen and drop what does not fit; this one keeps every node.
        let names: Vec<String> = root_view
            .iter()
            .map(|n| match n {
                Node::Element { tag, .. } => format!("`{tag}`"),
                Node::Use { name, .. } => format!("`{name}`"),
                _ => "a region".into(),
            })
            .collect();
        return Err(err_one(
            "lower-one-root",
            format!(
                "wrap the view's {} top-level nodes ({}) in one `column` to stack them, or one `row` to put them side by side, each node unchanged under it: the root view is exactly one node",
                root_view.len(),
                names.join(", ")
            ),
            root_view.get(1).map_or(root.span, Node::span),
        ));
    }
    if !matches!(root_view[0], Node::Element { .. }) {
        return Err(err_one(
            "lower-root-region",
            "the root of a view is a node; an `if`, `for`, or `match` cannot be the root (LLP 1010 §1: a keyed root could not reorder) — put it inside a `column` or a `main`",
            root_view[0].span(),
        ));
    }
    if l.cx.stops_before_view() {
        return Err(Vec::new());
    }
    l.host_transforms = tags::host_transform_recipients(l, view);
    if let Some(prep) = compiled {
        l.declare_component_defs(
            &prep.called,
            &prep.defs,
            &prep.site_contexts,
            &ex.body_instances,
        )?;
    }
    l.nodes(view, None, None, &scope, 0, None)?;
    if !l.errors.is_empty() {
        // Row slots name regions a refused element may not have lowered.
        return Err(Vec::new());
    }
    // Child state (LLP 1017 P4c): each lifted state is initialized where its
    // instance is created — in its owning arm's scope, now that the arms
    // exist, or, for a use outside every region, at the boot render (or with
    // the root's, `early`).
    for (i, owner) in ex.owners.iter().enumerate() {
        l.sharing.instance = ex.state_instances[i];
        let state = &root.states[i];
        match *owner {
            Owner::Root => {}
            Owner::Instance => {
                let init = l.expr_code(&state.expr, &scope, 0)?;
                l.b.set_slot_init(l.slots[i], init);
                // A state a component-owned resource reads starts with the
                // root's, before the boot settlement that asks it.
                if !ex.early.contains(&i) {
                    l.b.set_slot_late(l.slots[i]);
                }
            }
            Owner::Arm { tag, arm } => {
                let (id, arm_scope) =
                    l.arm_scopes
                        .get(&(tag, arm))
                        .cloned()
                        .ok_or_else(|| LowerError {
                            id: "lower-row-slot",
                            message: format!(
                                "child state `{}` names a region that was not lowered",
                                state.name
                            ),
                            span: state.span,
                        })?;
                l.sharing.arm = Some(id);
                let init = l.expr_code(&state.expr, &arm_scope, 0)?;
                l.sharing.arm = None;
                l.b.set_slot_init(l.slots[i], init);
                l.b.set_slot_owner(l.slots[i], id);
            }
        }
    }
    l.lower_component_bodies()?;
    l.bake_texts()?;
    // A refusal said after the elements' (none yet): never a plan beside it.
    if !l.errors.is_empty() {
        return Err(Vec::new());
    }
    // @ref LLP 1121 D10 — the icons a computed source may name.
    for icon in icons::kept(&l.cx) {
        l.b.icon(&icon.name, &icon.sf, &icon.view_box, &icon.path, &icon.svg);
    }
    Ok(())
}

impl<'a> Lowerer<'a> {
    /// The plan type id for a checked type.
    pub(crate) fn ty_id(&mut self, t: &Ty) -> Result<TypesId, LowerError> {
        Ok(match t {
            Ty::Number => self.b.primitive(TypeKind::Number),
            Ty::String => self.b.primitive(TypeKind::String),
            Ty::Enum(values) => self.b.string_enum(values),
            Ty::Id(_, contract_syntax::IdCarrier::Number) => self.b.primitive(TypeKind::Number),
            Ty::Id(_, contract_syntax::IdCarrier::String) => self.b.primitive(TypeKind::String),
            Ty::TaggedEnum(name) => tagged_enums::enum_ty_id(self, name)?,
            Ty::Bool => self.b.primitive(TypeKind::Bool),
            Ty::Unit => self.b.primitive(TypeKind::Unit),
            Ty::Option(inner) => {
                let e = self.ty_id(inner)?;
                self.b.option(e)
            }
            Ty::List(inner) | Ty::BoundedList(inner, _) => {
                let e = self.ty_id(inner)?;
                self.b
                    .list_with_maximum(e, t.list_maximum().and_then(std::num::NonZeroU32::new))
            }
            Ty::Record(name) => {
                if let Some(id) = self.ty_ids.get(name) {
                    return Ok(*id);
                }
                let fields = self.types.shapes.map.get(name).cloned().unwrap_or_default();
                let mut resolved = Vec::new();
                for (fname, fty) in &fields {
                    resolved.push((fname.clone(), self.ty_id(fty)?));
                }
                let refs: Vec<(&str, TypesId)> =
                    resolved.iter().map(|(n, t)| (n.as_str(), *t)).collect();
                let id = self.b.record(name, &refs);
                self.ty_ids.insert(name.clone(), id);
                id
            }
            Ty::Action(_) | Ty::Unknown => {
                return err(
                    "lower-unlowerable-type",
                    format!("`{t}` has no plan type"),
                    Span::default(),
                )
            }
        })
    }
    /// A tag's fixed row value as a constant body, built once per compile.
    fn fixed(&mut self, style: bool, value: &'static str) -> Code {
        if let Some(code) = self.fixed.get(&(style, value)) {
            return *code;
        }
        // A fixed style is an enum's name or a number in points.
        let v = match value.parse::<f64>() {
            Ok(n) if style => Value::Number(n),
            _ => Value::str(value),
        };
        let code = self.b.constant(&v);
        self.fixed.insert((style, value), code);
        code
    }

    pub(crate) fn expr_code(
        &mut self,
        e: &Expr,
        scope: &Scope,
        locals: u16,
    ) -> Result<Code, LowerError> {
        self.typed_code(e, scope, locals).map(|(code, _)| code)
    }

    /// A code body and the type of the value it leaves.
    pub(crate) fn typed_code(
        &mut self,
        e: &Expr,
        scope: &Scope,
        locals: u16,
    ) -> Result<(Code, Ty), LowerError> {
        self.typed_value(e, scope, locals, false)
    }

    pub(crate) fn typed_value(
        &mut self,
        e: &Expr,
        scope: &Scope,
        mut locals: u16,
        motion: bool,
    ) -> Result<(Code, Ty), LowerError> {
        let mut asm = Asm::new();
        let ty = expr::compile_value(self, &mut asm, e, scope, &mut locals, motion)?;
        Ok((self.b.code(asm), ty))
    }

    /// Lower sibling nodes under (`parent`, `arm`); `parent_tag` is the
    /// nearest enclosing element's tag (a region does not change it).
    #[allow(clippy::too_many_arguments)]
    fn node(
        &mut self,
        n: &Node,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        order: u32,
        scope: &Scope,
        locals: u16,
        parent_tag: Option<&str>,
        svg_limit: Option<keyframes::Limit>,
    ) -> Result<(), LowerError> {
        match n {
            Node::Element { .. } => {
                self.lower_element_node(n, parent, arm, order, scope, locals, parent_tag)
            }
            Node::Use {
                name,
                args,
                children,
                span,
            } => self.lower_component_use(
                name, args, children, *span, parent, arm, order, scope, locals, parent_tag,
            ),
            Node::Children { span } => self.lower_component_slot(*span, parent, arm, order),
            Node::When {
                tag,
                cond,
                then,
                otherwise,
                span,
            } => self.lower_when_node(
                *tag, cond, then, otherwise, *span, parent, arm, order, scope, locals, parent_tag,
                svg_limit,
            ),
            Node::Each {
                tag,
                var,
                index,
                list,
                key,
                body,
                span,
            } => self.lower_each_node(
                *tag,
                var,
                index.as_deref(),
                list,
                key,
                body,
                *span,
                parent,
                arm,
                order,
                scope,
                locals,
                parent_tag,
            ),
            Node::Match {
                tag,
                subject,
                some,
                none,
                span,
            } => self.lower_match_node(
                *tag, subject, some, none, *span, parent, arm, order, scope, locals, parent_tag,
            ),
            Node::MatchArms {
                tag,
                subject,
                outcome,
                arms,
                span,
            } => self.lower_match_arms(
                *tag,
                subject,
                outcome.as_deref(),
                arms,
                *span,
                parent,
                arm,
                order,
                scope,
                locals,
                parent_tag,
            ),
            Node::Let {
                name,
                value,
                body,
                span,
            } => {
                let mut next_order = order as usize;
                self.lower_let_node(
                    name,
                    value,
                    body,
                    *span,
                    parent,
                    arm,
                    &mut next_order,
                    scope,
                    locals,
                    parent_tag,
                )
            }
            Node::WithStyle { attrs, body, .. } => {
                let mut next_order = order as usize;
                self.lower_with_style_node(
                    attrs,
                    body,
                    parent,
                    arm,
                    &mut next_order,
                    scope,
                    locals,
                    parent_tag,
                )
            }
            Node::Empty(span) | Node::Section { span, .. } | Node::Slot { span, .. } => err(
                "lower-unexpanded-node",
                "pre-expansion vNext node survived into lowering (`P13`)",
                *span,
            ),
            Node::Hole(span) => err(
                "lower-typed-hole",
                "typed hole `?` cannot be lowered into a plan (`P13`)",
                *span,
            ),
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn lower_element_node(
        &mut self,
        n: &Node,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        order: u32,
        scope: &Scope,
        locals: u16,
        parent_tag: Option<&str>,
    ) -> Result<(), LowerError> {
        // LLP 1254.001 D2: if a top-level `<svg>` has a single non-constant conditional
        // child whose arms are plain SVG geometry, distribute `<svg>` over the arms so
        // each arm lowers and bakes as a static vector node.
        if self.svg_depth == 0 {
            if let Some(hoisted) =
                self.sharing
                    .svg_fold
                    .hoist_svg(n, &self.fns, &self.sharing.svg_arm_owners)
            {
                return self.node(
                    &hoisted, parent, arm, order, scope, locals, parent_tag, None,
                );
            }
        }
        let step = self
            .prepare_element(n, parent, arm, order, scope, locals, parent_tag)
            .map_err(|e| native::name_the_fix(n, e))?;
        self.svg_depth += step.enters as u32;
        let parent_positioned = std::mem::replace(&mut self.parent_positioned, step.positioned);
        let new_button_context = step.button_context.or(self.button_context);
        let button_context = std::mem::replace(&mut self.button_context, new_button_context);
        let menu_parent = std::mem::replace(&mut self.menu_parent, step.menu_parent);
        let bounded = std::mem::replace(&mut self.parent_bounded_column, step.bounded);
        let stacks = std::mem::replace(&mut self.parent_stacks, step.stacks);
        let nav_place = std::mem::replace(&mut self.nav_place, step.nav_place);
        let parent_axis = std::mem::replace(&mut self.parent_horizontal_flex, step.horizontal_flex);
        let below = match step.rows {
            0 if self.row_depth == 2 && step.tag != "column" => 0,
            0 => self.row_depth.saturating_sub(1),
            n => n,
        };
        let row_depth = std::mem::replace(&mut self.row_depth, below);
        let site_parent = self.site_parent.replace(step.id.0);
        let group = parent_tag == Some("dl") && tables::is_div(step.tag);
        let in_dl_group = std::mem::replace(&mut self.in_dl_group, group);
        let route_entry_var = self.route_entry_var.take();
        let lowered = self.nodes_ordered(
            step.children.as_ref(),
            Some(step.id),
            arm,
            &mut 0,
            scope,
            locals,
            Some(step.tag),
        );
        self.route_entry_var = route_entry_var;
        self.site_parent = site_parent;
        self.in_dl_group = in_dl_group;
        self.parent_horizontal_flex = parent_axis;
        self.nav_place = nav_place;
        self.row_depth = row_depth;
        self.parent_bounded_column = bounded;
        self.parent_stacks = stacks;
        self.button_context = button_context;
        self.menu_parent = menu_parent;
        self.parent_positioned = parent_positioned;
        self.svg_depth -= step.enters as u32;
        lowered
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn lower_when_node(
        &mut self,
        tag: u32,
        cond: &Expr,
        then: &[Node],
        otherwise: &[Node],
        span: Span,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        order: u32,
        scope: &Scope,
        locals: u16,
        parent_tag: Option<&str>,
        svg_limit: Option<keyframes::Limit>,
    ) -> Result<(), LowerError> {
        let (arm0, arm1, inner, prev_arm) = self.prepare_when(
            tag, cond, span, parent, arm, order, scope, locals, svg_limit,
        )?;
        let then_res =
            self.nodes_ordered(then, None, Some(arm0), &mut 0, &inner, locals, parent_tag);
        if let Some(old) = prev_arm {
            self.route_arm_name = old;
        }
        then_res?;
        self.nodes_ordered(
            otherwise,
            None,
            Some(arm1),
            &mut 0,
            &inner,
            locals,
            parent_tag,
        )
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn lower_each_node(
        &mut self,
        tag: u32,
        var: &str,
        index: Option<&str>,
        list: &Expr,
        key: &Expr,
        body: &[Node],
        span: Span,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        order: u32,
        scope: &Scope,
        locals: u16,
        parent_tag: Option<&str>,
    ) -> Result<(), LowerError> {
        let (arm0, inner, prev_entry) = self.prepare_each(
            tag, var, index, list, key, span, parent, arm, order, scope, locals,
        )?;
        let res = self.nodes_ordered(body, None, Some(arm0), &mut 0, &inner, locals, parent_tag);
        if let Some(old) = prev_entry {
            self.route_entry_var = old;
        }
        res
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn lower_match_node(
        &mut self,
        tag: u32,
        subject: &Expr,
        some: &(String, Vec<Node>),
        none: &[Node],
        span: Span,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        order: u32,
        scope: &Scope,
        locals: u16,
        parent_tag: Option<&str>,
    ) -> Result<(), LowerError> {
        let (arm0, arm1, some_scope, none_scope) = self.prepare_match(
            tag, subject, &some.0, span, parent, arm, order, scope, locals,
        )?;
        self.nodes_ordered(
            &some.1,
            None,
            Some(arm0),
            &mut 0,
            &some_scope,
            locals,
            parent_tag,
        )?;
        self.nodes_ordered(
            none,
            None,
            Some(arm1),
            &mut 0,
            &none_scope,
            locals,
            parent_tag,
        )
    }
}
