//! Compiled-once component lowering (LLP 1191 S4a).
//!
//! Only a pure display component is compiled once: it has no state, action, handler,
//! task or resource of its own, uses no other component, and holds nothing whose
//! lowering reads its place (an ancestor's tag or flag, or the document root).

use crate::{err, LowerError, Lowerer};
use contract_syntax::{Attr, Component, Expr, Node, Span};
#[cfg(test)]
use contract_types::Checked;
use exact_plan::{
    ActionsId, ActionsRange, ArgsRange, ArmsId, ComponentDefsId, ComponentSlotsRow,
    ComponentUsesRow, DerivesId, DerivesRange, NodesId, RegionKind, SlotsId, SlotsRange, TypesId,
    Value,
};
use std::collections::{BTreeMap, BTreeSet};

/// Ancestors under which a use stays inline: each sets a flag a body's lowering reads
/// (`svg_depth`, `row_depth`, `in_dl_group`, a paragraph or a `select` parent).
/// Note: `button` and `list` are checked per-element below (bare `button` with
/// `appearance="none"` and non-cell `list` with `listStyle="none"` do not taint
/// pure-display bodies; `LLP 1243.002` D4).
const BAD_TAGS: &[&str] = &[
    "canvas", "dialog", "dl", "g", "ol", "option", "p", "select", "svg", "table", "text", "time",
    "tr", "ul",
];
/// The element tags a compiled body may hold. Their lowering reads `parent_tag` only for
/// a paragraph, `select`, table or SVG parent, which [`PLAIN`] and [`BAD_TAGS`] exclude.
/// Self-contained `<svg>` subtrees manage `svg_depth` internally and are admitted when
/// rooted at `svg` (`LLP 1243.002` D4).
const BODY_TAGS: &[&str] = &[
    "view", "column", "row", "text", "image", "hr", "progress", "svg", "g", "path", "circle",
    "rect", "line", "polyline", "polygon",
];
/// SVG child tags allowed only inside a component-local `<svg>` root.
const SVG_INNER_TAGS: &[&str] = &["g", "path", "circle", "rect", "line", "polyline", "polygon"];
/// What each use's nearest enclosing element must be (including bare `button`).
const PLAIN: &[&str] = &["view", "column", "row", "button"];
/// What a body's root may be: its own lowering then reads `parent_tag` only to ask
/// whether it is a paragraph, which no use under a [`PLAIN`] container is in.
const ROOTS: &[&str] = &["view", "column", "row", "text", "svg", "progress"];
/// Attributes whose lowering reads an ancestor, a sibling or the document root.
const PLACED_ATTRS: &[&str] = &[
    "-exact-menu-keys",
    "-exact-menu-remove",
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
/// Nested unsettled derive reads a compiled body may add: the VM nests 64
/// (`runner/src/vm.rs`), and a caller's argument may already be
/// [`crate::sharing::MAX_SHARED_DEPTH`] deep.
const DERIVE_DEPTH: usize = 64 - crate::sharing::MAX_SHARED_DEPTH - 1;

/// Context key distinguishing compiled-once lowering variants of one component
/// (`LLP 1243.002` D4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub(crate) struct ContextKey {
    pub(crate) popover_child: bool,
    pub(crate) a11y_merged: bool,
}

impl ContextKey {
    /// Deterministic unique suffix for non-default context variants.
    pub(crate) fn def_name(self, base: &str) -> String {
        match (self.popover_child, self.a11y_merged) {
            (false, false) => base.to_owned(),
            (true, false) => format!("{base}$pop"),
            (false, true) => format!("{base}$a11y"),
            (true, true) => format!("{base}$pop$a11y"),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct CompiledDef<'a> {
    pub(crate) id: ComponentDefsId,
    pub(crate) ci: usize,
    pub(crate) arm: ArmsId,
    pub(crate) instance: u32,
    pub(crate) context: ContextKey,
    props: Vec<Option<DerivesId>>,
    /// Action-prop placeholder actions, aligned with `component.props` (`Some` only for `Ty::Action`).
    action_props: Vec<Option<ActionsId>>,
    /// Local state slots owned by `arm`.
    slots: Vec<SlotsId>,
    /// Local actions declared by this component (followed by `action_props` in `action_names`).
    local_actions: Vec<ActionsId>,
    /// Whether this def emitted a `component_def_frames` row or uses Slice-B features.
    framed: bool,
    derives: Vec<usize>,
    pub(crate) component: &'a Component,
}

/// The name tables an expression of one declaration compiles against.
pub(crate) struct Mappings<'a> {
    root: &'a Component,
    slots: Vec<SlotsId>,
    derives: Vec<DerivesId>,
    actions: Vec<ActionsId>,
    slot_names: std::collections::HashMap<&'a str, Result<usize, usize>>,
    action_names: std::collections::HashMap<&'a str, usize>,
    action_prop_types: BTreeMap<usize, usize>,
    active: (usize, Vec<Option<DerivesId>>, Option<u32>),
}

impl<'a> Mappings<'a> {
    fn new(root: &'a Component) -> Self {
        let active = (0, Vec::new(), None);
        Self {
            root,
            slots: Vec::new(),
            derives: Vec::new(),
            actions: Vec::new(),
            slot_names: std::collections::HashMap::new(),
            action_names: std::collections::HashMap::new(),
            action_prop_types: BTreeMap::new(),
            active,
        }
    }
}

#[derive(Default)]
pub(crate) struct Compiled<'a> {
    pub(crate) defs: BTreeMap<(String, ContextKey), CompiledDef<'a>>,
    pub(crate) site_contexts: BTreeMap<(String, Span), ContextKey>,
    pub(crate) active_component: usize,
    pub(crate) active_props: Vec<Option<DerivesId>>,
    pub(crate) active_action_prop_types: BTreeMap<usize, usize>,
    pub(crate) active_instance: Option<u32>,
    /// The declaration being lowered, `None` for the root: a queued choice compiles in it.
    pub(crate) active_def: Option<ComponentDefsId>,
    /// Each lowered declaration's name tables, for choices compiled after it.
    mappings: BTreeMap<u32, Mappings<'a>>,
}

/// Whether an attribute's lowering reads its place, or binds an event.
fn placed(a: &Attr) -> bool {
    PLACED_ATTRS.contains(&a.name.as_str())
        || a.name.starts_with("navigation")
        || contract_analyze::is_handler(&a.name, &a.value)
}

/// Whether a declaration's own view can be lowered once, away from its uses. `classes`:
/// whether a `class` may appear, which holds when no style brings a [`placed`] row.
fn display_only(c: &Component, classes: bool) -> bool {
    let Some(root_tag) = c.view.first().and_then(|root| {
        (c.view.len() == 1)
            .then(|| match root {
                Node::Element { tag, .. } if ROOTS.contains(&tag.as_str()) => Some(tag.as_str()),
                _ => None,
            })
            .flatten()
    }) else {
        return false;
    };
    let in_svg = root_tag == "svg";
    Node::walk(&c.view).all(|n| match n {
        Node::Element { tag, attrs, .. } => {
            BODY_TAGS.contains(&tag.as_str())
                && (in_svg || !SVG_INNER_TAGS.contains(&tag.as_str()))
                && (!in_svg || tag == "svg" || SVG_INNER_TAGS.contains(&tag.as_str()))
                && attrs.iter().all(|a| {
                    a.name != "a11y-merge"
                        && !placed(a)
                        && (classes || a.name != "class")
                        && !a.value.walk().any(|e| {
                            matches!(e, Expr::Ident(id, _) if id == contract_syntax::EXACT_RM_RESOURCE)
                        })
                })
        }
        // Build-time SVG vector baking (`exact-vector`) requires constant geometry and branch
        // selection; keep `<svg>` components with conditional children inlined so literal call
        // arguments fold before vector lowering.
        Node::When { .. } | Node::Match { .. } | Node::Each { .. } if in_svg => false,
        Node::Use { .. }
        | Node::Children { .. }
        | Node::WithStyle { .. }
        | Node::MatchArms { .. }
        | Node::Empty(_)
        | Node::Section { .. }
        | Node::Slot { .. }
        | Node::Hole(_) => false,
        _ => true,
    })
}

fn expr_reads<'a>(value: &'a Expr, names: &mut BTreeSet<&'a str>, bound: &mut Vec<&'a str>) {
    if let Expr::Ident(name, _) = value {
        if !bound.contains(&name.as_str()) {
            names.insert(name);
        }
    }
    for (child, binds) in value.scoped_operands() {
        let start = bound.len();
        bound.extend(binds.iter());
        expr_reads(child, names, bound);
        bound.truncate(start);
    }
}

fn component_reads(component: &Component) -> (BTreeSet<&str>, Vec<usize>) {
    if component.props.is_empty() && component.derives.is_empty() {
        return Default::default();
    }
    fn view<'a>(nodes: &'a [Node], names: &mut BTreeSet<&'a str>, bound: &mut Vec<&'a str>) {
        for node in nodes {
            if let Node::Each { list, key, .. } = node {
                expr_reads(list, names, bound);
                let start = bound.len();
                if let Some((_, binds)) = node.scoped_child_lists().next() {
                    bound.extend(binds.iter());
                }
                expr_reads(key, names, bound);
                bound.truncate(start);
            } else if let Node::Element {
                positional, attrs, ..
            } = node
            {
                for value in positional.iter().chain(
                    attrs
                        .iter()
                        .flat_map(contract_syntax::inline::attribute_values),
                ) {
                    expr_reads(value, names, bound);
                }
            } else {
                for value in node.exprs() {
                    expr_reads(value, names, bound);
                }
            }
            for (children, binds) in node.scoped_child_lists() {
                let start = bound.len();
                bound.extend(binds.iter());
                view(children, names, bound);
                bound.truncate(start);
            }
        }
    }
    let (mut names, mut bound) = (BTreeSet::new(), Vec::new());
    view(&component.view, &mut names, &mut bound);
    crate::components_frames::extra_framed_reads(component, &mut names);
    let order = derive_order(component, &mut names);
    (names, order)
}

use crate::components_frames::{bundled_family, style_prop_reads, style_results};

/// Each candidate's style attribute: its component, its rows, and whether it is a shorthand,
/// whose only admission check is a colour chosen by the system's scheme.
type StyleRows<'a> =
    BTreeMap<contract_syntax::Span, (&'a str, &'static [exact_kernel_style::StyleId], bool)>;

/// The design's family tokens, folded only when a shared component's font needs them.
type FamilyTokens<'f> = dyn Fn() -> &'f BTreeMap<String, Vec<String>> + 'f;

fn literal_inputs<'a>(
    c: &'a Component,
    types: &contract_types::ComponentTypes,
    file: &contract_syntax::File,
    family_tokens: &FamilyTokens<'_>,
    style_rows: &mut StyleRows<'a>,
) -> bool {
    use crate::{
        tags::{self, AttrTarget},
        values,
    };
    use contract_types::Ty;
    let props: BTreeMap<_, _> = c
        .props
        .iter()
        .zip(&types.props)
        .map(|(p, ty)| (p.name.as_str(), ty))
        .collect();
    let derives: BTreeMap<_, _> = c
        .derives
        .iter()
        .map(|d| (d.name.as_str(), &d.expr))
        .collect();

    for node in Node::walk(&c.view) {
        let Node::Element {
            tag,
            positional,
            attrs,
            ..
        } = node
        else {
            continue;
        };
        let reads_input = |value: &Expr| value.walk().any(|e| matches!(e, Expr::Ident(..)));
        if positional.first().is_some_and(|value| {
            tags::tag(tag)
                .and_then(|tag| tag.positional)
                .is_some_and(|prop| match values::prop_syntax(tag, prop) {
                    values::PropSyntax::Value => false,
                    values::PropSyntax::Symbol => {
                        !crate::components_frames::is_non_literal_symbol_expr(
                            value, &props, &derives,
                        )
                    }
                    _ => true,
                })
                && reads_input(value)
        }) {
            return true;
        }
        for a in attrs {
            if matches!(
                a.value,
                Expr::Str(..) | Expr::Number(..) | Expr::Bool(..) | Expr::None(..)
            ) {
                continue;
            }
            let name = if let Some((state, row)) = contract_syntax::state::state_of(&a.name) {
                if crate::states::literal_rows(state) && reads_input(&a.value) {
                    return true;
                }
                row
            } else {
                &a.name
            };
            if tags::requires_authored_value(name) && reads_input(&a.value) {
                return true;
            }
            let Some(target) = tags::attr(name) else {
                continue;
            };
            let operands = || style_results(&a.value).flat_map(Expr::walk);
            match target {
                AttrTarget::Prop(prop) | AttrTarget::InvertedBoolProp(prop) => {
                    if values::prop_syntax(name, prop) != values::PropSyntax::Value
                        && operands().any(|e| matches!(e, Expr::Ident(..)))
                    {
                        return true;
                    }
                    continue;
                }
                AttrTarget::Styles(_) | AttrTarget::Flex | AttrTarget::Shorthand => {}
                _ => continue,
            }
            let syntax = values::style_syntax(&target);
            if syntax != values::StyleSyntax::Value
                && operands().any(|e| matches!(e, Expr::Ident(..)))
            {
                let numeric_sides = syntax == values::StyleSyntax::Sides
                    && crate::components_frames::is_numeric_only_sides_expr(
                        &a.value,
                        &props,
                        &style_prop_reads(&a.value, &derives),
                    );
                if !numeric_sides {
                    return true;
                }
            }
            if !props.is_empty() && operands().any(|e| matches!(e, Expr::Ident(..))) {
                let read = style_prop_reads(&a.value, &derives);
                if read
                    .iter()
                    .filter_map(|name| props.get(name))
                    .any(|ty| **ty != Ty::Number)
                {
                    return true;
                }
            }
            if let AttrTarget::Styles(rows) = target {
                // Inline lowering resolves the element's family, including a class's
                // family, before validating literal weights and styles.
                use exact_kernel_style::StyleId;
                if !file.fonts.is_empty()
                    && rows
                        .iter()
                        .any(|row| matches!(row, StyleId::FontWeight | StyleId::FontStyle))
                    && bundled_family(file, family_tokens(), attrs)
                {
                    return true;
                }
                style_rows.insert(a.span, (&c.name, rows, false));
            }
            // Inline lowering checks each part of a shorthand chosen by a branch; a branch on
            // the system's scheme is refused there as it is for a longhand colour.
            if let (AttrTarget::Shorthand, Expr::Ternary(..)) = (target, &a.value) {
                let rows = crate::shorthands::rows(name);
                if values::scheme_colours(rows) {
                    style_rows.insert(a.span, (&c.name, rows, true));
                }
            }
        }
    }
    false
}

fn expanded_style_refusals<'a>(
    file: &'a contract_syntax::File,
    types: &contract_types::Types,
    expanded: &contract_syntax::Expanded,
    candidates: &StyleRows<'a>,
    folding: impl FnOnce() -> Option<&'a exact_forma::Folding>,
    #[cfg(test)] work: &mut AdmissionWork,
) -> BTreeSet<&'a str> {
    let mut refused = BTreeSet::new();
    if candidates.is_empty() {
        return refused;
    }
    #[cfg(test)]
    {
        work.walks += 1;
    }
    // Lowering declares these with the design, after admission: bind this file's own
    // profiles, axes and tokens, never what an earlier compile on this thread left.
    let _profiles = exact_kernel_style::style::profiled::declarations(
        file.color_profiles.iter().filter_map(|p| {
            let descriptor = |name: &str| {
                p.attrs
                    .iter()
                    .find_map(|a| match (&a.value, a.name == name) {
                        (Expr::Str(value, _), true) if !value.is_empty() => Some(value.as_str()),
                        _ => None,
                    })
            };
            let intent = descriptor("rendering-intent").unwrap_or("relative-colorimetric");
            Some((p.name.as_str(), descriptor("src")?, intent))
        }),
    );
    let mut cx = crate::cx::LowerCx::default();
    crate::theme::bind_axes(&mut cx, file);
    let (_theme, _) = crate::theme::lint_scope_folded(&mut cx, file, folding());
    let root = &expanded.root;
    let scope = types.component_scope(root, &types.components[0]);
    for node in Node::walk(&root.view) {
        #[cfg(test)]
        {
            work.nodes += 1;
        }
        let Node::Element { attrs, .. } = node else {
            continue;
        };
        for a in attrs {
            let Some(&(name, rows, shorthand)) = candidates.get(&a.span) else {
                continue;
            };
            if refused.contains(name) {
                continue;
            }
            let fails = if shorthand {
                crate::values::scheme_colour(a, rows).is_err()
            } else {
                let ty = contract_types::infer(&a.value, &scope, &types.shapes)
                    .unwrap_or(contract_types::Ty::Unknown);
                crate::values::check_style_value(&cx, a, rows, &ty, &[], &scope, &types.shapes)
                    .is_err()
            };
            if fails {
                refused.insert(name);
            }
        }
    }
    refused
}

#[cfg(test)]
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct AdmissionWork {
    walks: usize,
    nodes: usize,
    /// Folds of the design admission made.
    foldings: usize,
}

/// The deepest chain of unsettled derive reads a use of `c` starts, a prop read one more.
fn derive_depth(c: &Component) -> usize {
    if c.derives.is_empty() {
        return 1;
    }
    let index: BTreeMap<_, _> = (c.derives.iter().enumerate())
        .map(|(i, d)| (d.name.as_str(), i))
        .collect();
    let props: BTreeSet<_> = c.props.iter().map(|p| p.name.as_str()).collect();
    let mut depth = vec![0usize; c.derives.len()];
    for i in component_reads(c).1 {
        let (mut most, mut operands) = (0, vec![&c.derives[i].expr]);
        while let Some(e) = operands.pop() {
            if let Expr::Ident(n, _) | Expr::Call(n, _, _) = e {
                match index.get(n.as_str()) {
                    Some(&d) if d != i => most = most.max(depth[d]),
                    _ if props.contains(n.as_str()) => most = most.max(1),
                    _ => {}
                }
            }
            operands.extend(e.operands());
        }
        depth[i] = most + 1;
    }
    depth.into_iter().max().unwrap_or(0).max(1)
}

/// Whether an element's `class=` or own attributes set `name` to literal `value`.
fn attr_is_literal(
    attrs: &[Attr],
    styles: &BTreeMap<&str, &[Attr]>,
    name: &str,
    expected: &str,
) -> bool {
    if let Some(a) = attrs.iter().rev().find(|a| a.name == name) {
        return matches!(&a.value, Expr::Str(s, _) if s == expected);
    }
    let Some(Expr::Ident(class_name, _)) =
        attrs.iter().find(|a| a.name == "class").map(|a| &a.value)
    else {
        return false;
    };
    styles
        .get(class_name.as_str())
        .and_then(|rows| rows.iter().rev().find(|a| a.name == name))
        .is_some_and(|a| matches!(&a.value, Expr::Str(s, _) if s == expected))
}

/// Each retained use site's context in an expanded view: `Some(ContextKey)` when its
/// nearest element is a [`PLAIN`] container with no tainting ancestor, else `None`.
/// - `role="tabpanel"` does not taint pure-display bodies (`LLP 1243.002` D4).
/// - Bare buttons (`appearance="none"`) and non-cell lists (`listStyle="none"`) do not
///   taint pure-display bodies.
/// - `a11y-merge=true` propagates `a11y_merged: true` into `ContextKey` (which uses a
///   separate `$a11y` def variant and template substitution when `a11y_templates` holds
///   an entry for that component).
fn use_contexts<'a>(
    view: &'a [Node],
    styles: &BTreeMap<&str, &[Attr]>,
    allow_with_style: bool,
) -> BTreeMap<&'a str, Vec<(Span, Option<ContextKey>)>> {
    let scoped = |v: &Expr| matches!(v, Expr::Str(r, _) if r == "alertdialog");
    let mut out = BTreeMap::<&'a str, Vec<(Span, Option<ContextKey>)>>::new();
    // (node, nearest element plain, nearest element popover, under a11y-merge, bad ancestor)
    let mut stack: Vec<_> = (view.iter().rev())
        .map(|n| (n, false, false, false, false))
        .collect();
    while let Some((n, plain, pop, merged, bad)) = stack.pop() {
        let (plain, pop, merged, bad) = match n {
            Node::Use {
                name,
                children,
                span,
                ..
            } => {
                let context = (plain && !bad).then_some(ContextKey {
                    popover_child: pop,
                    a11y_merged: merged,
                });
                out.entry(name.as_str()).or_default().push((*span, context));
                // Also inspect uses inside slot fill children!
                if !children.is_empty() {
                    stack.extend(children.iter().rev().map(|c| (c, plain, pop, merged, bad)));
                }
                continue;
            }
            Node::WithStyle { .. } => (plain, pop, merged, bad || !allow_with_style),
            Node::Element { tag, attrs, .. } => {
                let bad_button =
                    tag == "button" && !attr_is_literal(attrs, styles, "appearance", "none");
                let bad_list =
                    tag == "list" && !attr_is_literal(attrs, styles, "listStyle", "none");
                let a11y_merge = attrs
                    .iter()
                    .any(|a| a.name == "a11y-merge" && matches!(a.value, Expr::Bool(true, _)));
                let bad_a11y_merge = attrs
                    .iter()
                    .any(|a| a.name == "a11y-merge" && !matches!(a.value, Expr::Bool(..)));
                (
                    PLAIN.contains(&tag.as_str()) && !bad_button,
                    attrs.iter().any(|a| a.name == "popover"),
                    merged || a11y_merge,
                    bad || BAD_TAGS.contains(&tag.as_str())
                        || bad_button
                        || bad_list
                        || bad_a11y_merge
                        || attrs.iter().any(|a| a.name == "role" && scoped(&a.value)),
                )
            }
            _ => (plain, pop, merged, bad),
        };
        for kids in n.child_lists().into_iter().rev() {
            stack.extend(kids.iter().rev().map(|c| (c, plain, pop, merged, bad)));
        }
    }
    out
}

pub(crate) struct Prepared {
    pub(crate) types: Option<contract_types::Types>,
    pub(crate) expanded: contract_syntax::Expanded,
    pub(crate) called: Vec<Component>,
    pub(crate) defs: BTreeMap<(String, ContextKey), ()>,
    pub(crate) site_contexts: BTreeMap<(String, Span), ContextKey>,
    pub(crate) a11y_templates: BTreeMap<String, Option<Expr>>,
}

/// Select pure display components with two or more uses reachable from the entry,
/// retaining every `(component, ContextKey)` variant with `>= 2` uses (capped at 2
/// variants per component) while selectively inlining singleton or tainted uses.
/// `None` keeps the whole file on inline expansion.
#[cfg(test)]
pub(crate) fn prepare(
    checked: &Checked<'_>,
    capture_callers: bool,
    work: &mut AdmissionWork,
) -> Option<Prepared> {
    prepare_with_expanded_tier(
        checked.file,
        &checked.types,
        &checked.expanded,
        capture_callers,
        false,
        work,
    )
}

pub(crate) fn prepare_with_expanded_tier(
    file: &contract_syntax::File,
    types: &contract_types::Types,
    expanded: &contract_syntax::Expanded,
    capture_callers: bool,
    allow_frames: bool,
    #[cfg(test)] work: &mut AdmissionWork,
) -> Option<Prepared> {
    let anchored = |c: &Component| {
        Node::walk(&c.view).any(|n| {
            matches!(n, Node::Element { attrs, .. } if attrs.iter().any(|a| a.name == "contextTarget"))
        })
    };
    if file.components.len() <= 1 || file.components.iter().any(anchored) {
        return None;
    }
    let mut use_counts = BTreeMap::<&str, usize>::new();
    for instance in expanded.instances.iter().skip(1) {
        *use_counts.entry(&instance.component).or_default() += 1;
    }
    if allow_frames {
        for (name, count) in crate::components_frames::reachable_component_use_counts(file) {
            let entry = use_counts.entry(name).or_default();
            *entry = (*entry).max(count);
        }
    }
    let classes = !file.styles.iter().any(|s| s.attrs.iter().any(placed));
    let style_map: BTreeMap<&str, &[Attr]> = file
        .styles
        .iter()
        .map(|s| (s.name.as_str(), s.attrs.as_slice()))
        .collect();
    // Folded once, and only when a candidate's font or style rows need the design.
    let folded = std::cell::OnceCell::new();
    #[cfg(test)]
    let foldings = std::cell::Cell::new(0);
    let folding = || {
        folded
            .get_or_init(|| {
                #[cfg(test)]
                foldings.set(foldings.get() + 1);
                crate::theme::lint_folding(file)
            })
            .as_ref()
    };
    let families = std::cell::OnceCell::new();
    let family_tokens = || {
        families.get_or_init(|| {
            folding()
                .into_iter()
                .flat_map(|folding| &folding.tokens)
                .filter(|token| token.kind == exact_forma::Kind::Family)
                .map(|token| {
                    let stacks = token.values.iter().map(|value| value.css()).collect();
                    (token.name.clone(), stacks)
                })
                .collect()
        })
    };
    let mut keep = BTreeSet::new();
    let mut framed_set = BTreeSet::new();
    let mut candidates = BTreeMap::new();
    for (ci, c) in file.components.iter().enumerate().skip(1) {
        let min_count = if allow_frames && expanded.unexpanded.contains(&c.name) {
            1
        } else {
            2
        };
        if use_counts.get(c.name.as_str()).copied().unwrap_or(0) < min_count {
            continue;
        }
        let Some(ct) = types.components.get(ci) else {
            continue;
        };
        let own = c.states.is_empty()
            && c.actions.is_empty()
            && c.resources.is_empty()
            && c.mutations.is_empty()
            && c.tasks.is_empty()
            && c.sequences.is_empty()
            && c.tools.is_empty()
            && c.provides.is_empty()
            && c.injects.is_empty()
            && c.params.list.is_empty()
            && c.anatomy.is_empty();
        let typed = (ct.props.iter())
            .all(|t| !matches!(t, contract_types::Ty::Action(_)) && t.is_complete())
            && ct.derives.iter().all(contract_types::Ty::is_complete);
        let mut rows = BTreeMap::new();
        if own
            && typed
            && display_only(c, classes)
            && derive_depth(c) <= DERIVE_DEPTH
            && !literal_inputs(c, ct, file, &family_tokens, &mut rows)
        {
            keep.insert(c.name.clone());
            candidates.append(&mut rows);
            continue;
        }
        if allow_frames {
            let mut is_framed = false;
            if crate::components_frames::framed_candidate(c, ct, classes, &mut is_framed)
                && derive_depth(c) <= DERIVE_DEPTH
                && !literal_inputs(c, ct, file, &family_tokens, &mut rows)
            {
                keep.insert(c.name.clone());
                if is_framed {
                    framed_set.insert(c.name.clone());
                }
                candidates.append(&mut rows);
            }
        }
    }
    for refused in expanded_style_refusals(
        file,
        types,
        expanded,
        &candidates,
        folding,
        #[cfg(test)]
        work,
    ) {
        keep.remove(refused);
    }
    if allow_frames {
        crate::components_frames::prune_nested_dag(file, &mut keep);
    }
    #[cfg(test)]
    {
        work.foldings += foldings.get();
    }
    if keep.is_empty() {
        return None;
    }
    // Precompute derive-hygienic a11y-merge templates for candidates so uses under
    // `a11y-merge=true` can compile once when extraction succeeds cleanly.
    let mut a11y_templates: BTreeMap<String, Option<Expr>> = BTreeMap::new();
    for c in file.components.iter().skip(1) {
        if keep.contains(&c.name) && !framed_set.contains(&c.name) {
            if let Ok(tmpl) = crate::a11y_merge::component_template(c) {
                a11y_templates.insert(c.name.clone(), tmpl);
            }
        }
    }
    // Selective per-use-site retention (`LLP 1243.002` D4):
    // First pass retains all candidate uses to classify every site's `ContextKey`.
    // Sites whose `(name, ContextKey)` group has >= 2 uses (and <= 2 variants per component)
    // remain compiled once; singleton or tainted uses are selectively inlined in the second pass.
    let mut allowed_sites: Option<BTreeSet<(String, Span)>> = None;
    loop {
        if keep.is_empty() {
            return None;
        }
        let (ex, called, errors) = contract_syntax::inline::expand_selective_sites(
            file,
            &keep,
            allowed_sites.as_ref(),
            capture_callers,
        );
        // Collect use contexts from the expanded root AND from kept component bodies (for nested DAG uses).
        let mut contexts = use_contexts(&ex.root.view, &style_map, allow_frames);
        let mut body_called: BTreeSet<&str> = BTreeSet::new();
        let mut body_sites: BTreeSet<(&str, Span)> = BTreeSet::new();
        if allow_frames {
            for c in called.iter().skip(1) {
                if keep.contains(&c.name) {
                    let body_ctxs = use_contexts(&c.view, &style_map, true);
                    for (name, list) in body_ctxs {
                        body_called.insert(name);
                        for &(sp, _) in &list {
                            body_sites.insert((name, sp));
                        }
                        let own = contexts.entry(name).or_default();
                        own.extend(list);
                    }
                }
            }
        }
        let mut next_keep = BTreeSet::new();
        let mut next_sites = BTreeSet::new();
        let mut defs = BTreeMap::new();
        let mut site_contexts = BTreeMap::new();
        for name in &keep {
            let all = contexts.get(name.as_str()).map_or(&[][..], Vec::as_slice);
            // Group valid sites by ContextKey. A site under `a11y-merge=true` is valid
            // only if the component has a clean derive-hygienic a11y template.
            let has_a11y_tmpl = a11y_templates.contains_key(name);
            let mut by_ctx: BTreeMap<ContextKey, Vec<Span>> = BTreeMap::new();
            for &(span, ctx) in all {
                let Some(ctx) = ctx else {
                    continue;
                };
                if ctx.a11y_merged && !has_a11y_tmpl {
                    continue;
                }
                by_ctx.entry(ctx).or_default().push(span);
            }
            // Keep contexts with >= 2 uses, OR >= 1 static use when referenced inside another
            // kept component body (whose own multiple uses multiply its dynamic occurrences,
            // e.g. `Price` inside `ProductCard` or `Tag` inside `ItemCard`).
            let min_uses = if allow_frames
                && (body_called.contains(name.as_str()) || expanded.unexpanded.contains(name))
            {
                1
            } else {
                2
            };
            let mut groups: Vec<(ContextKey, Vec<Span>)> = by_ctx
                .into_iter()
                .filter(|(_, spans)| spans.len() >= min_uses)
                .collect();
            groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
            groups.truncate(2);
            if groups.is_empty() {
                continue;
            }
            // If a single `(name, span)` appeared under multiple conflicting contexts (e.g.,
            // a single authored use inside an inlined helper called in two different contexts),
            // keep only spans whose context is unambiguous across all occurrences.
            let mut span_ctx: BTreeMap<Span, Option<ContextKey>> = BTreeMap::new();
            for &(span, ctx) in all {
                span_ctx
                    .entry(span)
                    .and_modify(|prev| {
                        if *prev != ctx {
                            *prev = None;
                        }
                    })
                    .or_insert(ctx);
            }
            let mut kept_any = false;
            for (ctx, spans) in groups {
                let clean: Vec<Span> = spans
                    .into_iter()
                    .filter(|sp| span_ctx.get(sp).copied().flatten() == Some(ctx))
                    .collect();
                if clean.len() < min_uses {
                    continue;
                }
                kept_any = true;
                defs.insert((name.clone(), ctx), ());
                for sp in clean {
                    next_sites.insert((name.clone(), sp));
                    site_contexts.insert((name.clone(), sp), ctx);
                }
            }
            if kept_any {
                next_keep.insert(name.clone());
            }
        }
        if allow_frames {
            crate::components_frames::prune_nested_dag(file, &mut next_keep);
            defs.retain(|(name, _), _| next_keep.contains(name));
            next_sites.retain(|(name, _)| next_keep.contains(name));
            site_contexts.retain(|(name, _), _| next_keep.contains(name));
        }
        // A retained body cannot inline individual nested uses. If context
        // pruning left one without a definition, take the full expansion.
        if next_keep == keep
            && body_sites
                .iter()
                .any(|(name, span)| !site_contexts.contains_key(&((*name).to_owned(), *span)))
        {
            return None;
        }
        let all_retained = contexts.iter().all(|(name, list)| {
            list.iter().all(|(sp, _)| {
                body_sites.contains(&(*name, *sp))
                    || next_sites.contains(&((*name).to_owned(), *sp))
            })
        });
        if next_keep == keep && all_retained {
            let full = &expanded.root;
            let same = errors.is_empty()
                && (allow_frames
                    || (ex.root.states.len() == full.states.len()
                        && ex.root.actions.len() == full.actions.len()));
            if !same || defs.is_empty() {
                return None;
            }
            let types = crate::components_frames::project_types(expanded, types, &ex).ok()?;
            return Some(Prepared {
                types,
                expanded: ex,
                called,
                defs,
                site_contexts,
                a11y_templates,
            });
        }
        keep = next_keep;
        allowed_sites = Some(next_sites);
    }
}

fn derive_order<'a>(c: &'a Component, reads: &mut BTreeSet<&'a str>) -> Vec<usize> {
    let names: BTreeMap<_, _> = c
        .derives
        .iter()
        .enumerate()
        .map(|(i, d)| (d.name.as_str(), i))
        .collect();
    let (mut vis, mut order) = (
        vec![false; c.derives.len()],
        Vec::with_capacity(c.derives.len()),
    );
    fn visit<'a>(
        i: usize,
        c: &'a Component,
        names: &BTreeMap<&str, usize>,
        reads: &mut BTreeSet<&'a str>,
        vis: &mut [bool],
        out: &mut Vec<usize>,
    ) {
        if std::mem::replace(&mut vis[i], true) {
            return;
        }
        let mut dependencies = BTreeSet::new();
        expr_reads(&c.derives[i].expr, &mut dependencies, &mut Vec::new());
        for &name in &dependencies {
            if let Some(&dependency) = names.get(name) {
                visit(dependency, c, names, reads, vis, out);
            }
        }
        reads.extend(dependencies);
        out.push(i);
    }
    for (i, derive) in c.derives.iter().enumerate() {
        if reads.contains(derive.name.as_str()) {
            visit(i, c, &names, reads, &mut vis, &mut order);
        }
    }
    order
}

impl<'a> Lowerer<'a> {
    /// Pass 1: declare `component_defs` rows, synthetic arms, and value-prop derives.
    pub(crate) fn declare_component_defs(
        &mut self,
        called_comps: &'a [Component],
        defs: &BTreeMap<(String, ContextKey), ()>,
        site_contexts: &BTreeMap<(String, Span), ContextKey>,
        body_instances: &BTreeMap<String, Vec<contract_syntax::Instance>>,
    ) -> Result<(), LowerError> {
        let unit = self.b.constant(&Value::Unit);
        self.components.site_contexts = site_contexts.clone();
        let comp_by_name: BTreeMap<&str, (usize, &'a Component)> = called_comps
            .iter()
            .enumerate()
            .skip(1)
            .map(|(ci, c)| (c.name.as_str(), (ci, c)))
            .collect();
        let mut roots = BTreeMap::new();
        for (name, context) in defs.keys() {
            let Some(&(ci, c)) = comp_by_name.get(name.as_str()) else {
                continue;
            };
            let ct = &self.types.components[ci];
            let arm = self
                .b
                .region(RegionKind::When, None, None, 0, unit, unit, 2)
                .1[0];
            let instance = self.sites.as_mut().map_or(0, |sites| {
                let root = *roots.entry(name).or_insert_with(|| {
                    sites.shared_body(c, body_instances.get(name).map(Vec::as_slice))
                });
                sites.region(0, c.span, Some(root));
                root
            });
            let start = self.b.plan().derives.len() as u32;
            let (read, derives) = component_reads(c);
            let mut props = Vec::with_capacity(c.props.len());
            let def_name = context.def_name(&c.name);
            for (pi, p) in c.props.iter().enumerate() {
                let pty = &ct.props[pi];
                let id = if !matches!(pty, contract_types::Ty::Action(_))
                    && read.contains(p.name.as_str())
                {
                    let ty = self.ty_id(pty)?;
                    let id = self.b.derive(&format!("{def_name}::{}", p.name), ty, unit);
                    self.b.set_derive_unsettled(id, Some(arm));
                    Some(id)
                } else {
                    None
                };
                props.push(id);
            }
            let range = DerivesRange {
                start,
                len: self.b.plan().derives.len() as u32 - start,
            };
            let id = self.b.component_def(&def_name, arm, range);

            // Slice-B framed declarations: local slots (owned by `arm`), local actions, and
            // action-prop placeholders. Emits a `component_def_frames` row only when needed
            // so Slice-A pure-display plans remain on `COMPONENTS_FORMAT_DIGEST`.
            let has_action_props = ct
                .props
                .iter()
                .any(|t| matches!(t, contract_types::Ty::Action(_)));
            let has_slot = crate::components_frames::has_children_slot(c);
            let has_nested = !crate::components_frames::direct_use_targets(c).is_empty();
            let framed = !c.states.is_empty()
                || !c.actions.is_empty()
                || has_action_props
                || has_slot
                || has_nested;

            let slots_start = self.b.plan().slots.len() as u32;
            let mut slots = Vec::with_capacity(c.states.len());
            for (si, s) in c.states.iter().enumerate() {
                let ty = self.ty_id(&ct.slots[si])?;
                let slot_name = format!("{def_name}::{}", s.name);
                let sid = self.b.slot(&slot_name, ty, unit);
                self.b.set_slot_owner(sid, arm);
                if let Some(sites) = &mut self.sites {
                    sites.slots.push(crate::sites::Declared {
                        name: slot_name,
                        span: s.span,
                        instance,
                        component: None,
                    });
                }
                slots.push(sid);
            }
            let slots_range = SlotsRange {
                start: slots_start,
                len: self.b.plan().slots.len() as u32 - slots_start,
            };

            let mut local_actions = Vec::with_capacity(c.actions.len());
            for (ai, a) in c.actions.iter().enumerate() {
                let mut params: Vec<(String, TypesId)> = Vec::with_capacity(a.params.len());
                for (pi, p) in a.params.iter().enumerate() {
                    params.push((p.name.clone(), self.ty_id(&ct.actions[ai][pi])?));
                }
                let params_ref: Vec<(&str, TypesId)> =
                    params.iter().map(|(n, t)| (n.as_str(), *t)).collect();
                let mut writes: Vec<SlotsId> = a
                    .effects()
                    .iter()
                    .filter_map(|e| {
                        c.states
                            .iter()
                            .position(|s| s.name == e.target)
                            .map(|idx| slots[idx])
                    })
                    .collect();
                self.local_write(&a.body, &mut writes);
                writes.sort_unstable_by_key(|s| s.0);
                writes.dedup();
                let action_name = format!("{def_name}::{}", a.name);
                let aid = self.b.action(&action_name, &params_ref, &writes, unit);
                if let Some(sites) = &mut self.sites {
                    sites.actions.push(crate::sites::Declared {
                        name: action_name,
                        span: a.span,
                        instance,
                        component: None,
                    });
                }
                local_actions.push(aid);
            }

            let action_props_start = self.b.plan().actions.len() as u32;
            let mut action_props = Vec::with_capacity(c.props.len());
            for (pi, p) in c.props.iter().enumerate() {
                let aid = if let contract_types::Ty::Action(Some(param_tys)) = &ct.props[pi] {
                    let mut params: Vec<(String, TypesId)> = Vec::with_capacity(param_tys.len());
                    for (idx, ty) in param_tys.iter().enumerate() {
                        params.push((format!("arg{idx}"), self.ty_id(ty)?));
                    }
                    let params_ref: Vec<(&str, TypesId)> =
                        params.iter().map(|(n, t)| (n.as_str(), *t)).collect();
                    Some(self.b.action(
                        &format!("{def_name}::action::{}", p.name),
                        &params_ref,
                        &[],
                        unit,
                    ))
                } else {
                    None
                };
                action_props.push(aid);
            }
            let action_props_range = ActionsRange {
                start: action_props_start,
                len: self.b.plan().actions.len() as u32 - action_props_start,
            };

            if framed {
                self.b
                    .component_def_frame(id, slots_range, action_props_range);
            }

            self.components.defs.insert(
                (c.name.clone(), *context),
                CompiledDef {
                    id,
                    ci,
                    arm,
                    instance,
                    context: *context,
                    props,
                    action_props,
                    slots,
                    local_actions,
                    framed,
                    derives,
                    component: c,
                },
            );
        }
        Ok(())
    }

    /// Pass 2: lower each declared component's derives and view under its own name
    /// tables, then restore the root's.
    pub(crate) fn lower_component_bodies(&mut self) -> Result<(), LowerError> {
        let mut root = Mappings::new(self.root);
        self.swap_mappings(&mut root);
        let flags = (self.menu_parent, self.button_context);
        let lowered = self.lower_bodies();
        (self.menu_parent, self.button_context) = flags;
        self.components.active_def = None;
        self.swap_mappings(&mut root);
        lowered
    }

    fn lower_bodies(&mut self) -> Result<(), LowerError> {
        let unit = self.b.constant(&Value::Unit);
        let mut child_templates = None;
        for def in self.components.defs.values().cloned().collect::<Vec<_>>() {
            let (c, ct) = (def.component, &self.types.components[def.ci]);
            let scope = self.types.component_scope(c, ct);
            let mut tables = Mappings::new(c);
            tables.slots = def.slots.clone();
            tables.slot_names = crate::root_names::slots(c);
            // Local actions first (matching `c.actions` indices), followed by action-prop placeholders.
            let mut actions = def.local_actions.clone();
            let mut action_names =
                crate::root_names::first(c.actions.iter().map(|a| a.name.as_str()));
            let mut action_prop_types = BTreeMap::new();
            for (pi, (p, aid)) in c.props.iter().zip(&def.action_props).enumerate() {
                if let Some(aid) = aid {
                    let idx = actions.len();
                    actions.push(*aid);
                    action_names.insert(p.name.as_str(), idx);
                    action_prop_types.insert(idx, pi);
                }
            }
            tables.actions = actions;
            tables.action_names = action_names;
            tables.action_prop_types = action_prop_types;
            tables.active = (def.ci, def.props, Some(def.instance));
            self.swap_mappings(&mut tables);
            self.derives = vec![DerivesId(0); c.derives.len()];
            for &di in &def.derives {
                let ty = self.ty_id(&ct.derives[di])?;
                let id = self.b.derive(&c.derives[di].name, ty, unit);
                self.b.set_derive_unsettled(id, Some(def.arm));
                self.derives[di] = id;
            }
            self.components.active_def = Some(def.id);
            (self.menu_parent, self.button_context) = (
                def.context
                    .popover_child
                    .then_some(crate::menu_rows::Parent::Popover),
                None,
            );
            // Compile local state initializers (evaluated in the def's frame upon instance creation).
            for (si, s) in c.states.iter().enumerate() {
                let code = self.expr_code(&s.expr, &scope, 0)?;
                self.b.set_slot_init(def.slots[si], code);
            }
            // Compile def-local derives.
            for &di in &def.derives {
                let code = self.expr_code(&c.derives[di].expr, &scope, 0)?;
                self.b.set_derive_body(self.derives[di], code);
            }
            // Compile def-local actions.
            for (ai, a) in c.actions.iter().enumerate() {
                let mut inner = scope.clone();
                let mut params = Vec::with_capacity(a.params.len());
                for (pi, p) in a.params.iter().enumerate() {
                    let at: u16 = crate::operand(pi, p.span, |most| {
                        format!(
                            "parameter `{}` is number {pi} of action `{}`, past {most}",
                            p.name, a.name
                        )
                    })?;
                    let ty = ct.actions[ai][pi].clone();
                    params.push((
                        p.name.clone(),
                        contract_types::Ref::Param(u32::from(at)),
                        ty,
                    ));
                }
                inner.push(params);
                self.action_body(def.local_actions[ai], &a.body, &inner)?;
            }
            let mut view = std::borrow::Cow::Borrowed(c.view.as_slice());
            if def.context.a11y_merged {
                crate::a11y_merge::mark_merged_view(view.to_mut(), c.span)?;
            } else if crate::a11y_merge::needs_pass(&view) {
                let templates = child_templates.get_or_insert_with(|| {
                    let mut templates = BTreeMap::new();
                    for ((name, _), child) in &self.components.defs {
                        if !child.framed && !templates.contains_key(name) {
                            if let Ok(template) =
                                crate::a11y_merge::component_template(child.component)
                            {
                                templates.insert(name.clone(), template);
                            }
                        }
                    }
                    templates
                });
                crate::a11y_merge::lower_a11y_merge_with_templates(view.to_mut(), Some(templates))
                    .map_err(|mut errs| errs.remove(0))?;
            }
            let outer_arm_owners = std::mem::take(&mut self.sharing.svg_arm_owners);
            self.nodes(&view, None, Some(def.arm), &scope, 0, None)?;
            self.sharing.svg_arm_owners = outer_arm_owners;
            self.swap_mappings(&mut tables);
            self.components.mappings.insert(def.id.0, tables);
        }
        Ok(())
    }

    fn swap_mappings(&mut self, m: &mut Mappings<'a>) {
        use std::mem::swap;
        swap(&mut self.root, &mut m.root);
        swap(&mut self.slots, &mut m.slots);
        swap(&mut self.derives, &mut m.derives);
        swap(&mut self.actions, &mut m.actions);
        swap(&mut self.slot_names, &mut m.slot_names);
        swap(&mut self.action_names, &mut m.action_names);
        let c = &mut self.components;
        swap(&mut c.active_component, &mut m.active.0);
        swap(&mut c.active_props, &mut m.active.1);
        swap(&mut c.active_action_prop_types, &mut m.action_prop_types);
        swap(&mut c.active_instance, &mut m.active.2);
    }

    /// Run `f` under the name tables of the declaration `def` (the root's when `None`).
    pub(crate) fn in_declaration<T>(
        &mut self,
        def: Option<ComponentDefsId>,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let Some((id, mut tables)) = def.and_then(|d| self.components.mappings.remove_entry(&d.0))
        else {
            return f(self);
        };
        self.swap_mappings(&mut tables);
        let out = f(self);
        self.swap_mappings(&mut tables);
        self.components.mappings.insert(id, tables);
        out
    }

    /// Lower one `Node::Use` targeting a compiled `ComponentDef`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lower_component_use(
        &mut self,
        name: &str,
        args: &[Attr],
        children: &[Node],
        span: Span,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        order: u32,
        scope: &contract_types::Scope,
        locals: u16,
        parent_tag: Option<&str>,
    ) -> Result<(), LowerError> {
        let context = self
            .components
            .site_contexts
            .get(&(name.to_owned(), span))
            .copied()
            .unwrap_or_default();
        let Some(def) = self.components.defs.get(&(name.to_owned(), context)) else {
            return err(
                "lower-uninlined-use",
                format!("component `{name}` was not inlined"),
                span,
            );
        };
        let (id, component, props, action_props) = (
            def.id,
            def.component,
            def.props.clone(),
            def.action_props.clone(),
        );
        let mut codes = Vec::new();
        for (prop, _) in component
            .props
            .iter()
            .zip(&props)
            .filter(|(_, row)| row.is_some())
        {
            let Some(arg) = args.iter().find(|a| a.name == prop.name) else {
                return err(
                    "lower-missing-prop",
                    format!("missing prop `{}` on `{name}`", prop.name),
                    span,
                );
            };
            codes.push(self.expr_code(&arg.value, scope, locals)?);
        }
        let use_id = self.b.component_use(
            ComponentUsesRow {
                def: id,
                parent,
                arm,
                order,
                args: ArgsRange::default(),
            },
            &codes,
        );
        // Slice-B: emit `component_use_frames` when this def takes action props OR this use
        // supplies `children` for a `slot` / `Node::Children`.
        let mut action_bindings: Vec<(ActionsId, Vec<exact_plan::Code>)> = Vec::new();
        for (prop, aid) in component.props.iter().zip(&action_props) {
            if aid.is_none() {
                continue;
            }
            let Some(arg) = args.iter().find(|a| a.name == prop.name) else {
                return err(
                    "lower-missing-prop",
                    format!("missing action prop `{}` on `{name}`", prop.name),
                    span,
                );
            };
            let Some((aname, curried_exprs)) =
                crate::components_frames::split_action_arg(&arg.value)
            else {
                return err(
                    "lower-action-prop",
                    format!(
                        "action prop `{}` on `{name}` must name an action or `action(args)`",
                        prop.name
                    ),
                    arg.span,
                );
            };
            let Some(&ai) = self.action_names.get(aname) else {
                return err(
                    "lower-unknown-action",
                    format!("`{aname}` is not an action in scope"),
                    arg.span,
                );
            };
            let target = self.actions[ai];
            let mut curried_codes = Vec::with_capacity(curried_exprs.len());
            for ce in curried_exprs {
                curried_codes.push(self.expr_code(ce, scope, locals)?);
            }
            action_bindings.push((target, curried_codes));
        }
        let slot_arm = if !children.is_empty() {
            let unit = self.b.constant(&Value::Unit);
            let fill_arm = self
                .b
                .region(RegionKind::When, None, None, 0, unit, unit, 2)
                .1[0];
            if let Some(sites) = &mut self.sites {
                sites.region(0, span, self.components.active_instance);
            }
            let host_instance = self.sites.as_ref().and_then(|sites| {
                sites.instances.iter().enumerate().find_map(|(idx, inst)| {
                    (inst.component == name && inst.span == Some(span)).then_some(idx as u32)
                })
            });
            if let Some(inst) = host_instance {
                self.site_slot_hosts.push(inst);
            }
            let lowered_fill = self.nodes_ordered(
                children,
                None,
                Some(fill_arm),
                &mut 0,
                scope,
                locals,
                parent_tag,
            );
            if host_instance.is_some() {
                self.site_slot_hosts.pop();
            }
            lowered_fill?;
            Some(fill_arm)
        } else {
            None
        };
        if !action_bindings.is_empty() || slot_arm.is_some() {
            let action_refs: Vec<(ActionsId, &[exact_plan::Code])> = action_bindings
                .iter()
                .map(|(t, c)| (*t, c.as_slice()))
                .collect();
            self.b.component_use_frame(use_id, &action_refs, slot_arm);
        }
        if let Some(sites) = self.sites.as_mut().filter(|sites| sites.capture_uses) {
            let end = sites.extents.get(&span).copied().unwrap_or(span);
            sites.component_uses.push((span, end));
        }
        Ok(())
    }

    /// Lower one `Node::Children` (`slot`) yield site inside a Slice-B compiled component def.
    pub(crate) fn lower_component_slot(
        &mut self,
        span: Span,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        order: u32,
    ) -> Result<(), LowerError> {
        let Some(def) = self.components.active_def else {
            return err(
                "lower-uninlined-use",
                "`children` is inlined away before lowering",
                span,
            );
        };
        self.b.component_slot(ComponentSlotsRow {
            def,
            parent,
            arm,
            order,
        });
        Ok(())
    }
}

#[cfg(test)]
#[path = "components_tests.rs"]
mod admission_tests;
