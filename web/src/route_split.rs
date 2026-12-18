use crate::{census::Census, plan::Plan, projection::props};
use exact_core_engine::{DevStyleSnapshot, SsrNode};
use exact_kernel_style::PropId;
use exact_plan::{Items, Opcode, StrId, Value};

const SPLIT_MINIMUM_PX: u16 = 900;

pub(crate) fn pane(plan: &Plan, site: usize) -> bool {
    props::has_prop(plan, site, PropId::NavigationKey)
        && !props::has_prop(plan, site, PropId::NavigationBack)
}

fn literal<'a>(plan: &'a Plan, site: usize, property: PropId) -> Option<&'a str> {
    let binding = props::binding(plan, site, property)?;
    literal_value(plan, binding.expr)
}

pub(crate) fn literal_value(plan: &exact_plan::Plan, value: exact_plan::Code) -> Option<&str> {
    let mut code = exact_plan::bytecode::instructions(plan.code(value));
    let value = code.next()?.ok()?;
    let end = code.next()?.ok()?;
    (value.op == Opcode::Str && end.op == Opcode::Return && code.next().is_none())
        .then(|| plan.str(StrId(value.args[0] as u32)))
}

pub(crate) fn default_binding(
    plan: &exact_plan::Plan,
    prop: PropId,
    expr: exact_plan::Code,
) -> bool {
    browser_default(prop, || literal_value(plan, expr))
}

pub(crate) fn browser_default<'a>(
    property: PropId,
    value: impl FnOnce() -> Option<&'a str>,
) -> bool {
    match property {
        PropId::NavigationSplit => value() == Some("none"),
        PropId::NavigationHistory => value() == Some("back forward"),
        _ => false,
    }
}

pub(crate) fn width(plan: &Plan, site: usize) -> Option<f64> {
    if !pane(plan, site) {
        return None;
    }
    let width = literal(plan, site, PropId::NavigationSplit)?
        .trim()
        .parse::<f64>()
        .ok()?;
    (width > 0.0 && width.is_finite()).then_some(width)
}

pub(crate) fn bound_width(plan: &Plan, site: usize) -> bool {
    pane(plan, site)
        && props::binding(plan, site, PropId::NavigationSplit)
            .is_some_and(|b| literal_value(plan, b.expr).is_none())
}

pub(crate) fn pane_width(plan: &Plan, site: usize, attrs: &mut Vec<String>) -> bool {
    if let Some(width) = width(plan, site) {
        attrs.push(format!("'data-route-list':splitActive?'{width}':''"));
    } else if bound_width(plan, site) {
        attrs.push("'data-route-width':splitActive||null".into());
    } else {
        return false;
    }
    true
}

pub(crate) fn pane_row(row: String, key: Option<String>, width: Option<String>) -> String {
    if let Some(value) = width {
        format!("((splitActive)=>({row}))(routeWidth({value}))")
    } else if let Some(key) = key {
        format!("((splitActive)=>({row}))(routeSplitRoot({key}))")
    } else {
        row
    }
}

pub(crate) fn bound(plan: &Plan) -> bool {
    *plan.facts.bound_split.get_or_init(|| {
        has_declaration(plan) && (0..plan.nodes.len()).any(|i| bound_width(plan, i))
    })
}

pub(crate) fn is_placeholder(plan: &Plan, site: usize) -> bool {
    literal(plan, site, PropId::NavigationSplit) == Some("placeholder")
}

pub(crate) fn push_placeholder_attr(
    split: bool,
    plan: &Plan,
    site: usize,
    prop: PropId,
    attrs: &mut Vec<String>,
) {
    if split && prop == PropId::NavigationSplit && is_placeholder(plan, site) {
        attrs.push("'data-route-split-empty':''".into());
    }
}

pub(crate) fn selected(plan: &Plan) -> bool {
    plan.router.is_some()
        && (bound(plan)
            || !plan.route_splits.is_empty()
            || has_declaration(plan)
                && (0..plan.nodes.len()).any(|site| width(plan, site).is_some()))
}

/// Unified split-activation predicate (`LLP 1212.002` D4): active on standalone
/// and `--embed` builds, suppressed only for light-DOM `--fragment` snippets.
pub(crate) fn active(plan: &Plan, census: &Census) -> bool {
    census.fragment.is_none() && selected(plan)
}

/// True when any declarative split pane opts into user resizing (`minPane`/`maxPane`).
pub(crate) fn has_resizable(plan: &Plan) -> bool {
    plan.route_splits.iter().any(|s| s.max_pane > s.min_pane)
}

fn has_declaration(plan: &Plan) -> bool {
    plan.bindings
        .iter()
        .any(|b| b.kind == exact_plan::BindingKind::Prop && b.id == PropId::NavigationSplit as u16)
}

pub(crate) fn unwitnessed(
    plan: &Plan,
    documents: &[(String, String)],
) -> Result<Option<usize>, Box<exact_diag::Diagnostic>> {
    if plan.router.is_none() || !has_declaration(plan) {
        return Ok(None);
    }
    let mut missing: std::collections::BTreeSet<_> = (0..plan.nodes.len())
        .filter(|&site| width(plan, site).is_some())
        .collect();
    for (url, _) in documents {
        if missing.is_empty() {
            break;
        }
        let runner = crate::projection::boot(exact_plan::Plan::clone(plan), url)?;
        let mut nodes = runner.roots();
        while let Some(id) = nodes.pop() {
            let node = runner.view_node(id).expect("a mounted node");
            nodes.extend(node.child_nodes().map(|child| child.id));
            if let Some(site) = runner.view_site(id) {
                let site = site.0 as usize;
                if missing.contains(&site) {
                    if !stack_root(&node, &runner) {
                        return Ok(Some(site));
                    }
                    missing.remove(&site);
                }
            }
        }
    }
    Ok(missing.first().copied())
}

pub(crate) fn owns_property(plan: &Plan, site: usize, property: PropId) -> bool {
    property == PropId::NavigationSplit
        && (width(plan, site).is_some()
            || bound_width(plan, site)
            || is_placeholder(plan, site)
            || pane(plan, site) && literal(plan, site, property) == Some("none"))
}

/// True when `site` is a route pane carrying a `navigationPresentation` binding (literal or
/// conditional, e.g. `navigationPresentation="modal"` or `navigationPresentation=(e.name=="add"?"modal":"")`).
pub(crate) fn owns_modal_presentation(plan: &Plan, site: usize) -> bool {
    pane(plan, site) && props::has_prop(plan, site, PropId::NavigationPresentation)
}

/// True when any route pane in `plan` authors `navigationPresentation`.
pub(crate) fn has_route_modal(plan: &Plan) -> bool {
    plan.router.is_some() && (0..plan.nodes.len()).any(|site| owns_modal_presentation(plan, site))
}

pub(crate) fn sheet_style(plan: &Plan) -> &'static str {
    if plan.router.is_some()
        && plan.view_bindings().any(|b| {
            b.kind == exact_plan::BindingKind::Prop && b.id == PropId::NavigationDetent as u16
        })
    {
        include_str!("route-sheet.css")
    } else {
        ""
    }
}

pub(crate) fn modal_attrs(value: &str, key: &str, role: bool) -> String {
    let dialog = if role {
        ""
    } else {
        ",role:m?'dialog':null,'aria-modal':m?'true':null"
    };
    format!("...((v,m=v==='modal'||v==='sheet'||v==='fullscreen')=>({{navigationpresentation:v,'data-route-modal':m?{key}:null{dialog}}}))({value})")
}

/// Compact Escape-key dismissal runtime for modal route panes (`LLP 1245`, P9: 0 B when unused).
pub(crate) const MODAL_ESCAPE_JS: &str = "addEventListener('keydown',e=>{if(e.key!=='Escape'||e.defaultPrevented||r.querySelector('dialog:modal,:popover-open'))return;if(r.querySelector('[data-route-modal]:not([inert])')){e.preventDefault();turn(()=>{nav=routeMove('back',nav);});}});";

/// Append cold HTML attributes for a modal route pane (`data-route-modal`, `role="dialog"`, `aria-modal="true"`).
pub(crate) fn append_cold_modal_attrs(
    plan: &Plan,
    site: usize,
    node: &exact_core_engine::SsrNode<'_>,
    attrs: &mut String,
) {
    if owns_modal_presentation(plan, site)
        && node
            .props
            .str(PropId::NavigationPresentation)
            .is_some_and(|v| matches!(v, "modal" | "sheet" | "fullscreen"))
    {
        attrs.push_str(" data-route-modal=\"\"");
        if node.props.str(PropId::AccessibilityRole).is_none() {
            attrs.push_str(" role=\"dialog\" aria-modal=\"true\"");
        }
    }
}

fn threshold(split: &exact_plan::RouteSplitsRow) -> u32 {
    match split.min_width {
        0 => exact_route::ViewportGeometry::COMPACT_MAX_PX,
        width => width,
    }
}

fn min_query(plan: &Plan) -> String {
    let min_px = plan
        .route_splits
        .iter()
        .map(threshold)
        .min()
        .unwrap_or(u32::from(SPLIT_MINIMUM_PX));
    format!("(min-width:{min_px}px)")
}

fn is_ancestor_route(plan: &Plan, anc: usize, mut cur: usize) -> bool {
    while let Some(parent) = plan.routes.get(cur).and_then(|r| r.parent) {
        let p = parent.0 as usize;
        if p == anc {
            return true;
        }
        cur = p;
    }
    false
}

// A cold list cannot carry HTML inert because it may open wide. Where CSS
// interactivity is unavailable, hide focus targets without expanding rows
// or columns that the table layout has collapsed.
const LIST_COVER: &str = "clip-path:polygon(0 0)!important;interactivity:inert!important;\
@supports not (interactivity:inert){:is(&,& *):not(thead,tbody,tfoot,tr,col,colgroup){visibility:hidden!important}}";

pub(crate) fn style_for(plan: &Plan, embed: bool) -> String {
    if !selected(plan) {
        return String::new();
    }
    // Only the split's inline axis is fixed. Leave content height intrinsic.
    let container = if plan.facts.container_units.get() {
        "container-type:inline-size;"
    } else {
        ""
    };
    if !plan.route_splits.is_empty() {
        let mut by_min: std::collections::BTreeMap<u32, Vec<u32>> =
            std::collections::BTreeMap::new();
        for s in &plan.route_splits {
            let widths = by_min.entry(threshold(s)).or_default();
            if !widths.contains(&s.width) {
                widths.push(s.width);
            }
        }
        let sheet = !embed && !sheet_style(plan).is_empty();
        let sheet_ex = sheet
            .then_some(",:has(+[data-route-top=true][navigationpresentation=modal])")
            .unwrap_or("");
        let sheet_not = sheet
            .then_some(":not(:has(+[data-route-top=true][navigationpresentation=modal]))")
            .unwrap_or("");
        let mut style = format!(
            "@layer{{[data-route-top]{{transition-behavior:normal!important}}\
[data-route-top=false]:not([data-route-list]{sheet_ex}){{clip-path:polygon(0 0)!important;interactivity:inert!important}}"
        );
        for min_w in by_min.keys() {
            let rule = format!(
                "@container exact-split (width<{min_w}px){{[data-route-list][data-route-min=\"{min_w}\"][data-route-top=false]{sheet_not}{{{LIST_COVER}}}}}"
            );
            if embed {
                style.push_str(&rule);
            } else {
                style.push_str(&format!(
                    "@media not (horizontal-viewport-segments:2){{{rule}}}"
                ));
            }
        }
        if !embed {
            style.push_str(
                "@media (horizontal-viewport-segments:2){[data-route-col=\"0\"][data-route-split-fold-hide]{clip-path:polygon(0 0)!important;interactivity:inert!important}}",
            );
        }
        style.push_str(
            "}[data-route-top=false]{visibility:hidden;pointer-events:none}\
[data-route-split-empty]{display:none}\
[data-route-split-host],:has(>[data-route-top]){container:exact-split/inline-size;min-inline-size:0}",
        );
        let resizable = has_resizable(plan);
        if resizable {
            style.push_str(
                "[data-route-split-rail]{position:absolute;inset:0;pointer-events:none;z-index:2}\
[data-route-split-sep]{position:absolute;top:0;bottom:0;inline-size:8px;margin-inline-start:-4px;cursor:col-resize;pointer-events:auto;touch-action:none;user-select:none}\
[data-route-split-sep]:focus-visible{outline:2px solid currentColor;outline-offset:-2px}",
            );
        }
        // Collect nested (col 0 -> col 1) split pairs for zero-CLS 3-pane cold SSR fallback.
        let mut nested_by_min: std::collections::BTreeMap<u32, Vec<(u32, u32, u32, u32)>> =
            std::collections::BTreeMap::new();
        for parent in &plan.route_splits {
            for child in &plan.route_splits {
                if parent.route != child.route
                    && is_ancestor_route(plan, parent.route.0 as usize, child.route.0 as usize)
                {
                    let entry = nested_by_min.entry(threshold(child)).or_default();
                    let tuple = (
                        parent.width,
                        threshold(parent),
                        child.width,
                        threshold(child),
                    );
                    if !entry.contains(&tuple) {
                        entry.push(tuple);
                    }
                }
            }
        }
        for (min_w, widths) in by_min {
            style.push_str(&format!("@container exact-split (min-width:{min_w}px){{"));
            for w in widths {
                let list = format!(
                    "[data-route-list=\"{w}\"][data-route-min=\"{min_w}\"][data-route-top=false]"
                );
                let list_empty = format!(
                    "[data-route-list=\"{w}\"][data-route-min=\"{min_w}\"][data-route-top=true]:has(~[data-route-split-empty])"
                );
                let detail = format!("{list}~[data-route-top=true]:not([data-route-modal])");
                let empty = format!(
                    "[data-route-list=\"{w}\"][data-route-min=\"{min_w}\"][data-route-top=true]~[data-route-split-empty]"
                );
                style.push_str(&format!(
                    "{list},{list_empty},{detail},{empty}{{{container}position:absolute!important;box-sizing:border-box!important;min-inline-size:0!important;max-inline-size:none!important}}\
{list},{list_empty}{{visibility:visible;pointer-events:auto;inset-inline-start:var(--exact-col-offset,0px)!important;inset-inline-end:auto!important;inline-size:var(--exact-col-width,{w}px)!important}}\
{detail}{{inset-inline-start:var(--exact-detail-offset,{w}px)!important;inset-inline-end:0!important;inline-size:auto!important}}\
{empty}{{display:block!important;inset-inline-start:var(--exact-detail-offset,{w}px)!important;inset-inline-end:0!important;inline-size:auto!important}}"
                ));
            }
            if let Some(pairs) = nested_by_min.get(&min_w) {
                for &(pw, pmin, cw, cmin) in pairs {
                    let p_sel = format!(
                        "[data-route-list=\"{pw}\"][data-route-min=\"{pmin}\"][data-route-col=\"0\"][data-route-top=false]"
                    );
                    let c_sel = format!(
                        "[data-route-list=\"{cw}\"][data-route-min=\"{cmin}\"][data-route-col=\"1\"][data-route-top=false]"
                    );
                    let c_top = format!(
                        "[data-route-list=\"{cw}\"][data-route-min=\"{cmin}\"][data-route-col=\"1\"][data-route-top=true]"
                    );
                    let sum = pw + cw;
                    style.push_str(&format!(
                        "{p_sel}~{c_sel},{p_sel}~{c_top}:has(~[data-route-split-empty]){{inset-inline-start:var(--exact-col-offset,{pw}px)!important;inline-size:var(--exact-col-width,{cw}px)!important;visibility:visible;pointer-events:auto}}\
{p_sel}~{c_sel}~[data-route-top=true]:not([data-route-modal]),{p_sel}~{c_top}~[data-route-split-empty]{{inset-inline-start:var(--exact-detail-offset,{sum}px)!important}}"
                    ));
                }
            }
            style.push('}');
        }
        // Standalone builds only: dual-screen foldable viewport segments (`LLP 1212.002` D2).
        if !embed {
            let hide_rail = if resizable {
                "[data-route-split-rail]{display:none!important}"
            } else {
                ""
            };
            style.push_str(&format!(
                "@media (horizontal-viewport-segments:2){{\
[data-route-list][data-route-top=false],[data-route-list][data-route-top=true]:has(~[data-route-split-empty]){{{container}position:absolute!important;box-sizing:border-box!important;visibility:visible;pointer-events:auto;inset-inline:auto!important;left:env(viewport-segment-left 0 0)!important;width:env(viewport-segment-width 0 0)!important}}\
[data-route-list][data-route-top=false]~[data-route-top=true]:not([data-route-modal]),[data-route-list][data-route-top=true]~[data-route-split-empty]{{{container}display:block!important;position:absolute!important;box-sizing:border-box!important;inset-inline:auto!important;left:env(viewport-segment-left 1 0)!important;width:env(viewport-segment-width 1 0)!important}}\
:dir(rtl) [data-route-list][data-route-top=false],:dir(rtl) [data-route-list][data-route-top=true]:has(~[data-route-split-empty]){{left:env(viewport-segment-left 1 0)!important;width:env(viewport-segment-width 1 0)!important}}\
:dir(rtl) [data-route-list][data-route-top=false]~[data-route-top=true]:not([data-route-modal]),:dir(rtl) [data-route-list][data-route-top=true]~[data-route-split-empty]{{left:env(viewport-segment-left 0 0)!important;width:env(viewport-segment-width 0 0)!important}}\
[data-route-col=\"0\"][data-route-split-fold-hide]{{visibility:hidden!important;pointer-events:none!important}}{hide_rail}}}"
            ));
        }
        return style;
    }
    // An explicitly visible child can paint and take focus inside a hidden ancestor.
    let covered = "[data-route-list][data-route-top=false]";
    let width_ex = bound(plan).then_some("[data-route-width],").unwrap_or("");
    let modal_ex = (!embed && !sheet_style(plan).is_empty())
        .then_some(",:has(+[data-route-top=true][navigationpresentation=modal])")
        .unwrap_or("");
    let mut style = format!(
        "@layer{{[data-route-top]{{transition-behavior:normal!important}}\
[data-route-top=false]:not({width_ex}[data-route-list]{modal_ex}){{clip-path:polygon(0 0)!important;interactivity:inert!important}}\
@media (width<{SPLIT_MINIMUM_PX}px){{{covered}{{{LIST_COVER}}}}}}}\
[data-route-top=false]{{visibility:hidden}}"
    );
    let mut widths: Vec<_> = (0..plan.nodes.len())
        .filter_map(|site| width(plan, site))
        .collect();
    widths.sort_unstable_by(f64::total_cmp);
    widths.dedup();
    style.push_str(&format!("@media {}{{", min_query(plan)));
    for width in widths {
        let list = format!("[data-route-list=\"{width}\"][data-route-top=false]");
        let detail = format!("{list}~[data-route-top=true]:not([data-route-modal])");
        style.push_str(&format!(
            concat!(
                "{list},{detail}{{{container}position:absolute!important;box-sizing:border-box!important;",
                "min-inline-size:0!important;max-inline-size:none!important}}",
                "{list}{{visibility:visible;inset-inline-start:0!important;",
                "inset-inline-end:auto!important;inline-size:{width}px!important}}",
                "{detail}{{inset-inline-start:{width}px!important;",
                "inset-inline-end:0!important;inline-size:auto!important}}"
            ),
            container = container,
            list = list,
            detail = detail,
            width = width,
        ));
    }
    style.push('}');
    if bound(plan) {
        style.push_str(concat!(
            "[data-route-width]{visibility:visible;position:absolute!important;box-sizing:border-box;inline-size:var(--route-width)!important;inset-inline-end:auto!important}",
            "[data-route-width]~[data-route-top=true]:not([data-route-modal]){position:absolute!important;inset-inline-start:var(--route-width)!important}",
            "[data-route-split-empty]{display:none!important}",
            "[data-route-width][data-route-top=true]>[data-route-split-empty]{display:flex!important;position:absolute!important;box-sizing:border-box;inset-block:0;inset-inline-start:100%;inline-size:calc(100vw - var(--route-width))}"
        ));
    }
    style
}

pub(crate) fn selected_stack<'a>(plan: &Plan, runner: &'a DevStyleSnapshot) -> Option<&'a Items> {
    let slot = plan.slot(plan.router?);
    let Value::Record(router) = runner.slot(plan.str(slot.name))? else {
        return None;
    };
    let [tab, Value::List(tabs), ..] = &router[..] else {
        return None;
    };
    tabs.iter().find_map(|value| {
        let Value::Record(row) = value else {
            return None;
        };
        let [name, Value::List(stack)] = &row[..] else {
            return None;
        };
        (name == tab).then_some(stack)
    })
}

fn visit_key(value: &Value) -> Option<String> {
    let Value::Record(visit) = value else {
        return None;
    };
    let Value::Number(id) = visit.first()? else {
        return None;
    };
    Some(id.to_string())
}

fn visit_route_name(value: &Value) -> Option<&str> {
    let Value::Record(visit) = value else {
        return None;
    };
    visit.get(1)?.as_str()
}

/// Cold SSR column assignment for declarative `plan.route_splits` (`LLP 1212.002` D2).
/// Returns `(Some((width, min_width)) if this visit is a split list column, col_index, fold_hide)`.
pub(crate) fn cold_decl_split_info(
    plan: &Plan,
    runner: &DevStyleSnapshot,
    key: &str,
    embed: bool,
) -> Option<(Option<(u32, u32)>, usize, bool)> {
    if plan.route_splits.is_empty() {
        return None;
    }
    let stack = selected_stack(plan, runner)?;
    let split_for = |r_idx: usize| {
        plan.route_splits
            .iter()
            .find(|s| s.route.0 as usize == r_idx)
    };
    let route_idx = |name: &str| plan.routes.iter().position(|r| plan.str(r.name) == name);
    let mut cols = vec![0usize; stack.len()];
    let mut col = 0usize;
    let mut prev_base: Option<usize> = None;
    let mut col_owner: [Option<usize>; 3] = [None; 3];
    for (i, entry) in stack.iter().enumerate() {
        let Some(r_idx) = visit_route_name(entry).and_then(route_idx) else {
            continue;
        };
        if i > 0 && col < 2 {
            if let Some(prev) = prev_base {
                if split_for(prev).is_some()
                    && is_ancestor_route(plan, prev, r_idx)
                    && col_owner[col] == Some(prev)
                {
                    col += 1;
                }
            }
        }
        cols[i] = col;
        if col_owner[col].is_none() {
            col_owner[col] = Some(r_idx);
        }
        prev_base = Some(r_idx);
    }
    let max_col = cols.iter().copied().max().unwrap_or(0);
    for (i, entry) in stack.iter().enumerate() {
        if visit_key(entry).as_deref() == Some(key) {
            let is_top = i + 1 == stack.len();
            let c = cols[i];
            let spec = visit_route_name(entry)
                .and_then(route_idx)
                .and_then(split_for)
                .filter(|_| is_top || c < max_col)
                .map(|s| (s.width, threshold(s)));
            let fold_hide = !embed && !is_top && spec.is_some() && c == 0 && max_col >= 2;
            return Some((spec, c, fold_hide));
        }
    }
    None
}

pub(crate) fn append_cold_split_attrs(
    covered: bool,
    decl_info: Option<(Option<(u32, u32)>, usize, bool)>,
    list: Option<f64>,
    attrs: &mut String,
) {
    use std::fmt::Write;
    let _ = write!(attrs, " data-route-top=\"{}\"", !covered);
    if let Some((spec, col, fold_hide)) = decl_info {
        if let Some((w, min_w)) = spec {
            let _ = write!(attrs, " data-route-list=\"{w}\" data-route-min=\"{min_w}\"");
        }
        let _ = write!(attrs, " data-route-col=\"{col}\"");
        if fold_hide {
            attrs.push_str(" data-route-split-fold-hide=\"\"");
        }
    } else if let Some(width) = list {
        let _ = write!(attrs, " data-route-list=\"{width}\"");
    }
}

pub(crate) fn cold_root(plan: &Plan, runner: &DevStyleSnapshot) -> Option<String> {
    visit_key(selected_stack(plan, runner)?.first()?)
}

pub(crate) fn cold_modal(plan: &Plan, node: &SsrNode<'_>, runner: &DevStyleSnapshot) -> bool {
    let Some(stack) = selected_stack(plan, runner) else {
        return false;
    };
    let above: std::collections::HashSet<_> = stack.iter().skip(1).filter_map(visit_key).collect();
    node.parent
        .and_then(|id| runner.view_node(id))
        .is_some_and(|parent| {
            parent.child_nodes().any(|pane| {
                pane.props.str(PropId::NavigationPresentation) == Some("modal")
                    && pane
                        .props
                        .str(PropId::NavigationKey)
                        .is_some_and(|key| above.contains(key))
            })
        })
}

pub(crate) fn stack_root(node: &SsrNode<'_>, runner: &DevStyleSnapshot) -> bool {
    node.props
        .str(PropId::NavigationKey)
        .and_then(|key| key.parse().ok())
        .is_some_and(|id| {
            runner.visit_location(id).is_some() && runner.location_beneath(id).is_none()
        })
}

fn fnv1a64_hex(seed: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in seed.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn pane_app_hash(plan: &Plan, app_id: Option<&str>) -> String {
    if let Some(id) = app_id.filter(|s| !s.is_empty()) {
        return fnv1a64_hex(id);
    }
    let mut sig = String::new();
    for r in &plan.routes {
        sig.push_str(plan.str(r.name));
        sig.push(':');
        sig.push_str(plan.str(r.pattern));
        sig.push(';');
    }
    fnv1a64_hex(&sig)
}

pub(crate) fn runtime_for(
    plan: &Plan,
    development: bool,
    controls: bool,
    embed: bool,
    app_id: Option<&str>,
) -> String {
    if !selected(plan) {
        return String::new();
    }
    let decl_split = !plan.route_splits.is_empty();
    let resizable = decl_split && has_resizable(plan);
    let fold_enabled = decl_split && !embed;
    let mut js = format!("const routeSplitMedia=matchMedia('{}');", min_query(plan));
    if decl_split {
        let mut splits = serde_json::Map::new();
        for s in &plan.route_splits {
            if let Some(row) = plan.routes.get(s.route.0 as usize) {
                let entry = if resizable {
                    serde_json::json!([s.width, threshold(s), s.min_pane, s.max_pane])
                } else {
                    serde_json::json!([s.width, threshold(s)])
                };
                splits.insert(plan.str(row.name).to_owned(), entry);
            }
        }
        js.push_str(&format!(
            "const routeSplits={}",
            serde_json::Value::Object(splits)
        ));
        if fold_enabled {
            js.push_str(",routeFoldMedia=matchMedia('(horizontal-viewport-segments:2)')");
        }
        if resizable {
            js.push_str(&format!(
                ",routeSplitKeyPrefix='exact:pane:{}:'",
                pane_app_hash(plan, app_id)
            ));
        }
        js.push(';');
    }
    let has_modal = has_route_modal(plan)
        || plan
            .routes
            .iter()
            .any(|r| r.presentation != exact_plan::RoutePresentation::Push);
    js.push_str(&crate::output::split_input_js(plan));
    let mut source = include_str!("route-split.js").to_owned();
    // Inner markers (`split-fold`, `split-resize`) MUST expand before enclosing `split-decl`.
    for (choice, selected) in [
        ("split-bound", bound(plan)),
        ("split-fold", fold_enabled),
        ("split-resize", resizable),
        ("split-decl", decl_split),
        ("split-modal", has_modal),
        ("split-scopes", crate::bindings::scoped(plan)),
        ("split-inert", crate::output::plan_has_inert(plan)),
        ("split-embed", embed),
        ("split-control", controls),
        (
            "split-position",
            !crate::route_scroll::scroll_kinds(plan).is_empty(),
        ),
        ("split-reading", development),
    ] {
        source = super::select_template(&source, choice, selected);
    }
    js.extend(source.lines().map(str::trim));
    js
}
