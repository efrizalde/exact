//! Admission and selective site-retention fixpoint for compiled-once components
//! (`LLP 1191` S4a, `LLP 1243.002` D4).

use crate::components::{component_reads, ContextKey};
use crate::components_frames::{bundled_family, style_prop_reads, style_results, SVG_INNER_TAGS};
use contract_syntax::{Attr, Component, Expr, Node, Span};
#[cfg(test)]
use contract_types::Checked;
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
    svg_tint_props: &mut BTreeSet<&'a str>,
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
                    if let AttrTarget::Styles(rows) = target {
                        if let Some(prop) = crate::components_svg_tint::direct_svg_tint_prop(
                            tag, a, rows, &props, &derives,
                        ) {
                            svg_tint_props.insert(prop);
                        } else {
                            return true;
                        }
                    } else {
                        return true;
                    }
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
    !svg_tint_props.is_empty() && !crate::components_svg_tint::is_self_contained_svg_component(c)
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
    pub(crate) walks: usize,
    pub(crate) nodes: usize,
    /// Folds of the design admission made.
    pub(crate) foldings: usize,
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
/// nearest element is a [`PLAIN`] container with no tainting ancestor and any SVG tint
/// prop argument is proved, else `None` with the failure tag.
fn use_contexts<'a>(
    view: &'a [Node],
    styles: &BTreeMap<&str, &[Attr]>,
    allow_with_style: bool,
    svg_tint_props: &BTreeMap<String, BTreeSet<String>>,
) -> BTreeMap<&'a str, Vec<(Span, Option<ContextKey>, Option<&'static str>)>> {
    let scoped = |v: &Expr| matches!(v, Expr::Str(r, _) if r == "alertdialog");
    let mut out = BTreeMap::<&'a str, Vec<(Span, Option<ContextKey>, Option<&'static str>)>>::new();
    // (node, nearest element plain, nearest element popover, under a11y-merge, bad ancestor)
    let mut stack: Vec<_> = (view.iter().rev())
        .map(|n| (n, false, false, false, false))
        .collect();
    while let Some((n, plain, pop, merged, bad)) = stack.pop() {
        let (plain, pop, merged, bad) = match n {
            Node::Use {
                name,
                args,
                children,
                span,
            } => {
                let tint_ok =
                    crate::components_svg_tint::use_tint_proved(name, args, svg_tint_props);
                let (context, bad_kind) = if !tint_ok {
                    (None, Some("unproved_tint"))
                } else if plain && !bad {
                    (
                        Some(ContextKey {
                            popover_child: pop,
                            a11y_merged: merged,
                        }),
                        None,
                    )
                } else {
                    (None, Some("tainted"))
                };
                out.entry(name.as_str())
                    .or_default()
                    .push((*span, context, bad_kind));
                // Also inspect uses inside slot fill children.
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
        None,
        work,
    )
}

pub(crate) fn prepare_with_expanded_tier(
    file: &contract_syntax::File,
    types: &contract_types::Types,
    expanded: &contract_syntax::Expanded,
    capture_callers: bool,
    allow_frames: bool,
    mut census: Option<&mut crate::FramingCensus>,
    #[cfg(test)] work: &mut AdmissionWork,
) -> Option<Prepared> {
    let anchored = |c: &Component| {
        Node::walk(&c.view).any(|n| {
            matches!(n, Node::Element { attrs, .. } if attrs.iter().any(|a| a.name == "contextTarget"))
        })
    };
    if file.components.len() <= 1 || file.components.iter().any(anchored) {
        if let Some(cs) = census.as_deref_mut() {
            cs.reject_all_unset("has-context-target");
        }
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
    let mut svg_tint_props: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (ci, c) in file.components.iter().enumerate().skip(1) {
        let min_count = if allow_frames && expanded.unexpanded.contains(&c.name) {
            1
        } else {
            2
        };
        let count = use_counts.get(c.name.as_str()).copied().unwrap_or(0);
        if count < min_count {
            if let Some(cs) = census.as_deref_mut() {
                cs.reject(&c.name, if count == 0 { "unused" } else { "single-use" });
            }
            continue;
        }
        let Some(ct) = types.components.get(ci) else {
            if let Some(cs) = census.as_deref_mut() {
                cs.reject(&c.name, "missing-types");
            }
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
        let candidate = if own && typed && display_only(c, classes) {
            Ok(false)
        } else if allow_frames {
            crate::components_frames::framed_candidate(c, ct, classes)
        } else if !own {
            Err("has-state-action-or-host-decls")
        } else if !typed {
            Err("incomplete-or-action-prop-types")
        } else {
            Err("non-display-view")
        };
        let mut rows = BTreeMap::new();
        let mut tint_props = BTreeSet::new();
        let admission = candidate.and_then(|framed| {
            if derive_depth(c) > DERIVE_DEPTH {
                Err("derive-depth-exceeded")
            } else if literal_inputs(c, ct, file, &family_tokens, &mut rows, &mut tint_props) {
                Err("literal-input")
            } else {
                Ok(framed)
            }
        });
        match admission {
            Ok(framed) => {
                keep.insert(c.name.clone());
                if framed {
                    framed_set.insert(c.name.clone());
                }
                if !tint_props.is_empty() {
                    svg_tint_props.insert(
                        c.name.clone(),
                        tint_props.into_iter().map(str::to_owned).collect(),
                    );
                }
                candidates.append(&mut rows);
            }
            Err(reason) => {
                if let Some(cs) = census.as_deref_mut() {
                    cs.reject(&c.name, reason);
                }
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
        if let Some(cs) = census.as_deref_mut() {
            cs.drop_candidate(refused, "expanded-style-refusal");
        }
    }
    if allow_frames {
        let before = census.is_some().then(|| keep.clone());
        crate::components_frames::prune_nested_dag(file, &mut keep);
        if let Some(before) = before {
            crate::components_census::record_pruned(
                census.as_deref_mut(),
                &before,
                &keep,
                "nested-dag-pruned",
            );
        }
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
    // Retain every `(name, ContextKey)` variant with `>= min_uses` (capped at 2 variants per
    // component) while selectively inlining singleton, tainted, or unproved-tint sites.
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
        let mut contexts = use_contexts(&ex.root.view, &style_map, allow_frames, &svg_tint_props);
        let mut body_called: BTreeSet<&str> = BTreeSet::new();
        let mut body_sites: BTreeMap<(&str, Span), BTreeSet<&str>> = BTreeMap::new();
        if allow_frames {
            for c in called.iter().skip(1) {
                if keep.contains(&c.name) {
                    let body_ctxs = use_contexts(&c.view, &style_map, true, &svg_tint_props);
                    for (name, list) in body_ctxs {
                        body_called.insert(name);
                        for &(sp, _, _) in &list {
                            body_sites.entry((name, sp)).or_default().insert(&c.name);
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
            if allowed_sites.is_none() {
                if let Some(cs) = census.as_deref_mut() {
                    cs.set_contexts(name, all);
                }
            }
            let has_a11y_tmpl = a11y_templates.contains_key(name);
            let mut by_ctx: BTreeMap<ContextKey, Vec<Span>> = BTreeMap::new();
            for &(span, ctx, _) in all {
                let Some(ctx) = ctx else {
                    continue;
                };
                if ctx.a11y_merged && !has_a11y_tmpl {
                    continue;
                }
                by_ctx.entry(ctx).or_default().push(span);
            }
            let had_valid_ctx = !by_ctx.is_empty();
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
                if let Some(cs) = census.as_deref_mut() {
                    cs.drop_candidate(
                        name,
                        crate::components_census::site_drop_reason(all, had_valid_ctx, false),
                    );
                }
                continue;
            }
            let mut span_ctx: BTreeMap<Span, Option<ContextKey>> = BTreeMap::new();
            for &(span, ctx, _) in all {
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
            } else if let Some(cs) = census.as_deref_mut() {
                cs.drop_candidate(
                    name,
                    crate::components_census::site_drop_reason(all, had_valid_ctx, true),
                );
            }
        }
        if allow_frames {
            let before = census.is_some().then(|| next_keep.clone());
            crate::components_frames::prune_nested_dag(file, &mut next_keep);
            if let Some(before) = before {
                crate::components_census::record_pruned(
                    census.as_deref_mut(),
                    &before,
                    &next_keep,
                    "nested-dag-pruned",
                );
            }
            defs.retain(|(name, _), _| next_keep.contains(name));
            next_sites.retain(|(name, _)| next_keep.contains(name));
            site_contexts.retain(|(name, _), _| next_keep.contains(name));
        }
        if next_keep == keep && !body_sites.is_empty() {
            let dropped = crate::components_frames::drop_uncovered_nested_parents(
                file,
                &mut next_keep,
                &body_sites,
                &site_contexts,
            );
            if dropped
                .iter()
                .any(|(name, _)| expanded.unexpanded.contains(name))
            {
                if let Some(cs) = census.as_deref_mut() {
                    cs.reject_all_unset("uncovered-body-site-fallback");
                }
                return None;
            }
            if !dropped.is_empty() {
                if let Some(cs) = census.as_deref_mut() {
                    for (name, reason) in dropped {
                        cs.drop_candidate(&name, reason);
                    }
                }
                keep = next_keep;
                allowed_sites = None;
                continue;
            }
        }
        let all_retained = contexts.iter().all(|(name, list)| {
            list.iter()
                .all(|(sp, _, _)| next_sites.contains(&((*name).to_owned(), *sp)))
        });
        if next_keep == keep && all_retained {
            let full = &expanded.root;
            let same = errors.is_empty()
                && (allow_frames
                    || (ex.root.states.len() == full.states.len()
                        && ex.root.actions.len() == full.actions.len()));
            if !same || defs.is_empty() {
                if let Some(cs) = census.as_deref_mut() {
                    cs.reject_all_unset("expansion-mismatch-fallback");
                }
                return None;
            }
            let Ok(types) = crate::components_frames::project_types(expanded, types, &ex) else {
                if let Some(cs) = census.as_deref_mut() {
                    cs.reject_all_unset("type-projection-fallback");
                }
                return None;
            };
            return Some(Prepared {
                types,
                expanded: ex,
                called,
                defs,
                site_contexts,
                a11y_templates,
            });
        }
        if next_keep != keep {
            keep = next_keep;
            allowed_sites = None;
        } else if allowed_sites.as_ref() == Some(&next_sites) {
            if let Some(cs) = census.as_deref_mut() {
                cs.reject_all_unset("site-fixpoint-fallback");
            }
            return None;
        } else {
            allowed_sites = Some(next_sites);
        }
    }
}
