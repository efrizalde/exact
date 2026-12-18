//! Pure iOS target admission check shared with `exact check ios` (`LLP 1258.003` D4.2/D4.3).

use exact_core_plan::native_tables::{
    is_alertdialog_role, is_popover_command, is_popover_hide_action, uikit_admits_popover_close,
    uikit_refuses_popover_root,
};
use exact_plan::{ArmsId, BindingKind, BindingsRow, NodesId, NodesRow, Plan};
use exact_schema::{ControlKind, NodeType, PropId};
use std::collections::BTreeSet;
use std::path::Path;

/// One structured iOS target admission refusal with actionable guidance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IosAdmissionRefusal {
    pub key: Option<String>,
    pub message: String,
    pub guidance: Option<String>,
    pub nodes: Vec<exact_plan::NodesId>,
    /// Specific operand of a single-node refusal, when the compiler knows it.
    pub binding: Option<exact_plan::BindingsId>,
}

impl IosAdmissionRefusal {
    /// Preserve a compiler-selected operand while mapping the other refusals to their nodes.
    pub fn sites(&self) -> BTreeSet<exact_core_plan::AdmissionSite> {
        use exact_core_plan::AdmissionSite::{Node, NodeBinding};
        self.nodes
            .iter()
            .map(|&node| match self.binding {
                Some(id) => NodeBinding(node, id),
                None => Node(node),
            })
            .collect()
    }
}

const ROTATION_HINT: &str = "On macOS, use a literal rotation around z. On iOS, use one rotate declaration with a literal angle or a Boolean choice between literal angles. If the guard reads a component prop, rotate a wrapper in the caller. Give the dataset literal keys and vary only their values. On a gesture node, rotate around the z axis. Move nonzero rotations off the transformDragFor handle and its ancestors.";

const SCALE_ORIGIN_HINT: &str = "Remove `transform-origin` from this node. For a scale pivot on iOS or macOS, put `scale` and a literal `transform-origin` on a wrapper. Keep rotation, translation, gestures and layout transitions on the child.";

pub const CONTROL_SIZE_HINT: &str = "Choose small, regular or large for a plain, bordered or bordered-prominent button. With host.ios.minimumOS of 26.0 or later, you can also use glass, prominent-glass, clear-glass or prominent-clear-glass.";

/// Maps well-known refused admission keys to concrete author guidance (`LLP 1258.003` D4.3).
pub fn format_refusal_guidance(raw: &str) -> (Option<String>, Option<String>) {
    for (key, hint) in [
        ("value.style.rotate_axis", ROTATION_HINT),
        ("value.style.rotate", ROTATION_HINT),
        ("value.style.transform_origin", SCALE_ORIGIN_HINT),
        ("value.style.control_size", CONTROL_SIZE_HINT),
        ("value.style.field_sizing", "use literal `field-sizing=\"content\"` on a textarea with `value` and an `input` handler that updates it, or use fixed sizing"),
        ("value.style.resize", "use literal `resize=\"none\"` on a textarea or omit `resize` to leave sizing to layout"),
        ("style.backdrop_filter", "use `backgroundMaterial=\"thin\"` (or `\"regular\"` / `\"thick\"` / `\"ultra-thin\"`) for a system material or its translucent fallback"),
        ("list.window-insets", "put padding and gap on the row wrapper inside the virtualized `<list>` rather than `padding`/`gap` directly on `<list>`"),
        ("handlers.event.transformgeometry", r#"If you only need the release, remove `transformDragFor` and `transformgeometry`. Put `gesture="photo-transform()"` and `transformrelease=` on the moving element."#),
        ("handlers.refresh-target", "attach `refresh=` only on `<scroll>` or `<list>` nodes"),
        ("value.prop.navigationDetent", "use ascending space-separated sheet heights such as `medium large`, `45% large`, `300 large` or `fit-content large` in every branch"),
        ("value.prop.navigationGrabber", "choose `visible`, `hidden` or `auto` in every branch"),
        ("prop.navigationDetent", "set `navigationDetent` on a dialog sheet or declare `detents` on the modal route"),
        ("prop.navigationGrabber", "set `navigationGrabber` on a dialog sheet"),
        ("prop.refreshing-target", "attach `refreshing=` only on `<scroll>` or `<list>` nodes"),
    ] {
        if raw.contains(key) {
            return (Some(key.into()), Some(hint.into()));
        }
    }
    (None, None)
}

/// The iOS archive omits the scene colour table, even when the build host has one.
#[cfg(test)]
pub(crate) fn ios_links(
    plan: &Plan,
    images: bool,
    tier2: bool,
    native_hints: bool,
    scene_admission: bool,
) -> Result<String, String> {
    exact_core_link::emit_uikit(plan, images, tier2, native_hints, scene_admission)
}

pub(crate) fn paint_sites(
    plan: &Plan,
    gaps: &[exact_plan::BindingsId],
) -> Vec<(NodesId, exact_plan::BindingsId)> {
    let gaps: BTreeSet<_> = gaps.iter().copied().collect();
    plan.nodes
        .iter()
        .enumerate()
        .flat_map(|(i, node)| {
            node.bindings
                .iter()
                .filter(|id| gaps.contains(id))
                .map(move |id| (NodesId(i as u32), id))
        })
        .collect()
}

pub fn last_prop(plan: &Plan, node: &NodesRow, prop: PropId) -> Option<BindingsRow> {
    node.bindings
        .iter()
        .map(|id| plan.binding(id))
        .filter(|b| b.kind == BindingKind::Prop && b.id == prop as u16)
        .last()
}

fn all_closed_words(
    plan: &Plan,
    binding: &BindingsRow,
    mut pred: impl FnMut(&str) -> bool,
) -> bool {
    let mut saw = false;
    let mut ok = true;
    let closed = exact_core_plan::closed_string_words(plan, binding, |word| {
        saw = true;
        ok &= pred(word);
    });
    closed && saw && ok
}

fn single_constant_word(plan: &Plan, binding: &BindingsRow) -> Option<String> {
    let mut first: Option<String> = None;
    let mut unique = true;
    let closed = exact_core_plan::closed_string_words(plan, binding, |word| {
        if word.is_empty() {
            unique = false;
        } else if let Some(prev) = first.as_deref() {
            if prev != word {
                unique = false;
            }
        } else {
            first = Some(word.to_owned());
        }
    });
    if closed && unique {
        first
    } else {
        None
    }
}

fn minute_picker_supported(plan: &Plan, node: &NodesRow) -> bool {
    let bound = |id, fallback| match last_prop(plan, node, id) {
        None => Some(fallback),
        Some(b) => exact_core_plan::clock_minutes(&single_constant_word(plan, &b)?),
    };
    last_prop(plan, node, PropId::Step).is_none()
        && matches!((bound(PropId::Min, 0), bound(PropId::Max, 1439)), (Some(min), Some(max)) if min <= max)
        && [PropId::Value, PropId::Start].into_iter().all(|id| {
            last_prop(plan, node, id)
                .and_then(|b| single_constant_word(plan, &b))
                .is_none_or(|v| exact_core_plan::clock_minutes(&v).is_some())
        })
}

fn node_scope(plan: &Plan, node: NodesId) -> Option<TargetScope> {
    let mut arms = Vec::new();
    let mut top = node;
    let (mut parent, mut arm) = (Some(node), None);
    // Each step discards one node or arm. A valid chain cannot be longer than the plan.
    for _ in 0..=plan.nodes.len() + plan.arms.len() {
        if let Some(n) = parent.take() {
            top = n;
            let row = plan.node(n);
            (parent, arm) = (row.parent, row.arm);
            continue;
        }
        let Some(a) = arm.take() else {
            return Some((top, arms));
        };
        arms.push(a);
        let region = plan.region(plan.arm(a).region);
        (parent, arm) = (region.parent, region.arm);
    }
    None
}

/// A site under a fixed, unselected arm cannot request a native presentation.
/// Keep the full plan for the engine, including original diagnostic sites.
pub fn inactive_site(plan: &Plan, node: NodesId) -> bool {
    node_scope(plan, node).is_some_and(|(_, arms)| {
        arms.into_iter()
            .any(|arm| exact_static_web::rust_snapshot::excludes_arm(plan, arm))
    })
}

type TargetScope = (NodesId, Vec<ArmsId>);

fn collect_alertdialog_popover_targets(plan: &Plan) -> Vec<(String, TargetScope)> {
    let mut candidates = Vec::new();
    let mut shadowed = BTreeSet::new();
    let mut any_open_non_alert_id = false;
    for (idx, node) in plan.nodes.iter().enumerate() {
        let node_id = NodesId(idx as u32);
        let id_binding = last_prop(plan, &node, PropId::Id);
        let guaranteed_popover = last_prop(plan, &node, PropId::Popover)
            .is_some_and(|b| all_closed_words(plan, &b, |_| true));
        let is_alertdialog = last_prop(plan, &node, PropId::AccessibilityRole)
            .is_some_and(|b| all_closed_words(plan, &b, is_alertdialog_role));
        if guaranteed_popover && is_alertdialog {
            if let (Some(id), Some(scope)) = (
                id_binding
                    .as_ref()
                    .and_then(|b| single_constant_word(plan, b)),
                node_scope(plan, node_id),
            ) {
                candidates.push((id, scope));
                continue;
            }
        }
        if let Some(id_b) = id_binding {
            let closed = exact_core_plan::closed_string_words(plan, &id_b, |id| {
                if !id.is_empty() {
                    shadowed.insert(id.to_owned());
                }
            });
            if !closed {
                any_open_non_alert_id = true;
            }
        }
    }
    if any_open_non_alert_id {
        candidates.clear();
    } else {
        candidates.retain(|(id, _)| !shadowed.contains(id));
    }
    candidates
}

pub(crate) fn product_refusals(plan: &Plan, has_canvas: bool, has_world: bool) -> Vec<String> {
    let mut refusals: Vec<_> = crate::selection::kind_refusals(plan, has_canvas || has_world)
        .into_iter()
        .map(|r| format!("{}. {}", r.description, r.guidance.trim_end_matches('.')))
        .collect();
    if has_canvas && exact_apple_stamp::vectors::needed(plan) {
        refusals.push(
            "this Canvas 2D catalogue has no Svg companion; separate those compositions".into(),
        );
    }
    if has_canvas && exact_core_link::plan_uses_material(plan) {
        refusals.push(
            "plans combining Canvas and native glass/materials are not yet supported on Apple"
                .into(),
        );
    }
    if has_canvas && exact_core_link::plan_uses_select(plan) {
        refusals.push("a select control alongside a Canvas 2D drawer".into());
    }
    if has_canvas && crate::selection::native(plan, "Range") {
        refusals.push("a range control alongside a Canvas 2D drawer".into());
    }
    if has_canvas && crate::selection::native(plan, "Switch") {
        refusals.push("a switch control alongside a Canvas 2D drawer".into());
    }
    if has_canvas && crate::selection::native(plan, "Time") {
        refusals.push("a time input alongside a Canvas 2D drawer".into());
    }
    if has_canvas && crate::selection::native(plan, "File") {
        refusals.push("a file input alongside a Canvas 2D drawer".into());
    }
    if has_canvas && crate::selection::native(plan, "Date") {
        refusals.push("a date input alongside a Canvas 2D drawer".into());
    }
    if has_canvas && exact_core_link::plan_uses_video(plan) {
        refusals.push("plans combining Canvas and <video> are not yet supported on Apple".into());
    }
    refusals
}

/// A linked window can start at an in-app path. Keep redirects, parameter
/// validation and URL spelling with the router that opens the window.
pub(crate) fn fresh_entry(
    plan: &Plan,
    manifest: &serde_json::Value,
) -> Result<Option<String>, String> {
    let Some(raw) = manifest["start_url"].as_str() else {
        return Ok(None);
    };
    if plan.router.is_none() || matches!(raw, "" | "/") {
        return Ok(None);
    }
    if !raw.starts_with('/')
        || raw.starts_with("//")
        || raw.contains('\\')
        || raw.chars().any(char::is_control)
    {
        return Err("/start_url must be a same-origin path beginning with one slash".into());
    }
    exact_core_route::canonical_url(plan, Some(raw))
        .map(Some)
        .map_err(|error| format!("/start_url {error}"))
}

/// Checks whether `plan` is admitted for native iOS without spawning Cargo or Swift.
pub fn admit_ios_plan(
    plan: &Plan,
    app_dir: &Path,
    is_origin: bool,
) -> Result<(), Vec<IosAdmissionRefusal>> {
    check_ios_plan(plan, app_dir, is_origin, true)
}

/// Run UIKit presentation checks even when shared engine admission already refused the plan.
pub fn check_ios_plan(
    plan: &Plan,
    app_dir: &Path,
    is_origin: bool,
    check_links: bool,
) -> Result<(), Vec<IosAdmissionRefusal>> {
    let manifest = contract::Manifest::read(app_dir).map_err(|message| {
        vec![IosAdmissionRefusal {
            nodes: Vec::new(),
            binding: None,
            key: None,
            message,
            guidance: Some("repair app.json before checking iOS".into()),
        }]
    })?;
    let mut refusals = Vec::new();
    if let Err(message) = fresh_entry(plan, &manifest.json) {
        refusals.push(IosAdmissionRefusal {
            nodes: Vec::new(),
            binding: None,
            key: Some("start_url".into()),
            message,
            guidance: Some("use a path declared in the app's routes".into()),
        });
    }
    if let Err(message) = crate::build::haptics::Patterns::for_plan(app_dir, &manifest.json, plan) {
        refusals.push(IosAdmissionRefusal {
            nodes: Vec::new(),
            binding: None,
            key: Some("apple.haptics".into()),
            message,
            guidance: Some("check the cue and bundle-relative resource paths in app.json".into()),
        });
    }
    let tier2 = !is_origin && crate::selection::needs_tier2_text(plan);
    let has_world = manifest
        .json
        .get("worlds")
        .and_then(|v| v.as_object())
        .is_some_and(|worlds| !worlds.is_empty());
    let canvas = !has_world && crate::selection::app_drawers_requested(plan, app_dir, false);
    if let Err(message) =
        crate::build::clipboard::select(plan, &manifest.json, !is_origin && !canvas && !has_world)
    {
        refusals.push(IosAdmissionRefusal {
            nodes: Vec::new(),
            binding: None,
            key: Some("command.copyText".into()),
            message,
            guidance: None,
        });
    }
    // An account-origin product skips the core admission that refuses `orientationlock`
    // everywhere until a target has a consumer (LLP 1172.008.001 D3).
    let orientation = exact_schema::PropId::Orientationlock as u16;
    if is_origin
        && plan
            .bindings
            .iter()
            .any(|b| b.kind == exact_plan::BindingKind::Prop && b.id == orientation)
    {
        refusals.push(IosAdmissionRefusal {
            nodes: Vec::new(),
            binding: None,
            key: Some("prop.orientationlock".into()),
            message: "Omit `orientationlock`. This target cannot change the orientation policy for a mounted view.".into(),
            guidance: None,
        });
    }
    let wake = if is_origin || canvas || has_world {
        exact_apple_stamp::classify::unlinked_wakelock(plan)
    } else {
        None
    };
    let placement = if canvas || is_origin {
        exact_apple_stamp::classify::unlinked_list_placement(plan)
    } else {
        None
    };
    let command = crate::build::sharing::command_refusal(plan, canvas, is_origin);
    for (key, message) in [command, placement, wake].into_iter().flatten() {
        refusals.push(IosAdmissionRefusal {
            nodes: Vec::new(),
            binding: None,
            key: Some(key.into()),
            message: message.into(),
            guidance: None,
        });
    }
    if let Some((node, message)) = crate::build::button_metrics::target_error(plan, &manifest) {
        let binding = plan.node(node).bindings.iter().find(|&id| {
            let b = plan.binding(id);
            b.kind == BindingKind::Style && b.id == exact_schema::StyleId::ControlSize as u16
        });
        refusals.push(IosAdmissionRefusal {
            nodes: vec![node],
            binding,
            key: Some("style.control_size".into()),
            message: message.into(),
            guidance: Some(message.into()),
        });
    }
    if (canvas || has_world || is_origin) && crate::build::button_metrics::sized(plan) {
        refusals.push(IosAdmissionRefusal {
            nodes: Vec::new(),
            binding: None,
            key: Some("style.control_size".into()),
            message: crate::build::button_metrics::UNSUPPORTED.into(),
            guidance: Some("omit -exact-control-size or use a standalone UIKit product".into()),
        });
    }
    for r in crate::selection::kind_refusals(plan, canvas || has_world) {
        refusals.push(IosAdmissionRefusal {
            key: Some(r.key),
            message: format!("UIKit cannot present {}. {}", r.description, r.guidance),
            guidance: Some(r.guidance),
            nodes: r.nodes,
            binding: None,
        });
    }
    if plan
        .nodes
        .iter()
        .any(|node| node.node_type == NodeType::Svg as u8)
    {
        let (_, vector_refusals) = exact_vector::lower::lower_plan(plan, None);
        refusals.extend(
            vector_refusals
                .into_iter()
                .map(|issue| IosAdmissionRefusal {
                    key: Some("host.ios.vector".into()),
                    message: format!("UIKit cannot draw {}", issue.what),
                    guidance: Some(issue.fix),
                    nodes: vec![NodesId(issue.site)],
                    binding: issue.binding,
                }),
        );
    }
    for (site, name) in crate::selection::style_refusals_for_product(plan, tier2, canvas) {
        refusals.push(IosAdmissionRefusal {
            nodes: Vec::new(),
            binding: None,
            key: Some(format!("host.ios.node.{site}.style.{name}")),
            message: format!("UIKit cannot present {name} on plan node {site}"),
            guidance: Some(if name.ends_with("DragFor") {
                format!("Give {name} one literal ancestor id and bind its release action on the handle. A photo also needs transformgeometry and a clipping parent.")
            } else if canvas && matches!(name, "rotate" | "rotate_axis" | "layout_transition") {
                let attr = if name == "layout_transition" { "-exact-layout-transition" } else { "rotate" };
                format!("Remove {attr} from this node or use a product without a Canvas drawer.")
            } else if matches!(name, "rotate" | "rotate_axis") {
                ROTATION_HINT.into()
            } else if name == "transform_origin" {
                SCALE_ORIGIN_HINT.into()
            } else {
                format!("remove {name} from this node")
            }),
        });
    }
    if is_origin {
        return refusals.is_empty().then_some(()).ok_or(refusals);
    }
    if exact_core_link::plan_uses_native_views(plan)
        || crate::build::native_views::local::has_calls(plan)
    {
        if let Err(errors) = crate::build::native_views::local::check(
            plan,
            app_dir,
            exact_module_schema::Target::Ios,
        ) {
            refusals.extend(errors.into_iter().map(|error| IosAdmissionRefusal {
                nodes: error.node.into_iter().collect(),
                binding: None,
                key: Some("host.ios.native-views.missing-module".into()),
                message: error.message,
                guidance: Some(
                    "add the Swift provider under `modules/<slug>/ios/` or a legacy view under `modules/apple/`"
                        .into(),
                ),
            }));
        }
    }

    let select_control = crate::selection::select_control(plan, canvas, false);
    let slider = crate::selection::slider(plan, canvas, false);
    let switch_control = crate::selection::switch_control(plan, canvas, false);
    let file_picker = crate::selection::file_picker(plan, canvas, false);
    let date_picker = crate::selection::date_picker(plan, canvas, false);
    check_uikit_nodes(
        plan,
        select_control,
        slider,
        switch_control,
        file_picker,
        date_picker,
        &mut refusals,
    );
    if !check_links {
        return refusals.is_empty().then_some(()).ok_or(refusals);
    }
    let vectors = crate::selection::native(plan, "Svg");
    let images = crate::selection::native(plan, "Image") || vectors;
    let scene_admission = crate::selection::native(plan, "Head")
        || crate::selection::landmarks(plan)
        || crate::selection::colour_scopes(plan)
        || exact_core_link::plan_uses_set_scheme(plan);
    let native_hints = crate::selection::native_hints(plan)
        || select_control
        || slider
        || switch_control
        || file_picker
        || date_picker
        || plan
            .bindings
            .iter()
            .any(|b| exact_core_plan::presentation::resolves_policy(&b))
        || scene_admission
        || crate::selection::alerts(plan)
        || exact_core_link::dialog_commands_required(plan)
        || crate::selection::visual_effects(plan)
        || crate::selection::snap(plan)
        || crate::selection::navigation_chrome(plan)
        || crate::selection::hrefs(plan)
        || exact_core_link::plan_uses_material(plan)
        || exact_core_link::plan_uses_box_shadow(plan)
        || crate::selection::uses_box_transforms(plan)
        || exact_core_link::plan_uses_scroll_edge(plan)
        || exact_core_link::plan_uses_press_feedback(plan)
        || exact_core_link::plan_uses_animations(plan)
        || exact_core_link::plan_uses_video(plan)
        || exact_core_link::plan_uses_native_views(plan)
        || exact_core_link::plan_uses_refresh(plan)
        || crate::selection::viewport(plan);

    let mut paint_gaps = Vec::new();
    if let Err(err) = exact_core_link::emit_uikit_with_sites(
        plan,
        images,
        tier2,
        native_hints,
        scene_admission,
        false,
        &mut paint_gaps,
    ) {
        if !paint_gaps.is_empty() {
            for (node, id) in paint_sites(plan, &paint_gaps) {
                refusals.push(IosAdmissionRefusal {
                    key: Some("style-binding.computed".into()),
                    message: err.clone(),
                    guidance: Some(exact_core_link::UIKIT_PAINT_REPAIR.into()),
                    nodes: vec![node],
                    binding: Some(id),
                });
            }
            return Err(refusals);
        }
        let raw = err.to_string();
        let (key, guidance) = format_refusal_guidance(&raw);
        let message = match &guidance {
            Some(hint) => format!("exact-core-link did not admit plan whole: {raw}; fix: {hint}"),
            None => format!("exact-core-link did not admit plan whole: {raw}"),
        };
        refusals.push(IosAdmissionRefusal {
            nodes: Vec::new(),
            binding: None,
            key,
            message,
            guidance,
        });
    }

    refusals.is_empty().then_some(()).ok_or(refusals)
}

/// A native bar presents flat actions. A link can open a submenu. A repeated route
/// can have several live instances, each with the same local menu id.
pub(crate) fn bar_menu_nodes(plan: &Plan) -> BTreeSet<NodesId> {
    use exact_plan::EventKind;
    use PropId::*;
    let mut accepted = BTreeSet::new();
    if plan.router.is_none()
        || !plan
            .bindings
            .iter()
            .any(|b| b.kind == BindingKind::Prop && b.id == Popover as u16)
    {
        return accepted;
    }
    let word =
        |n, prop| last_prop(plan, &plan.node(n), prop).and_then(|b| single_constant_word(plan, &b));
    let has = |n, prop| last_prop(plan, &plan.node(n), prop).is_some();
    let mut by_parent = vec![Vec::new(); plan.nodes.len()];
    for (at, n) in plan.nodes.iter().enumerate() {
        let parent = n.parent.or_else(|| {
            exact_apple_stamp::classify::ancestor_nodes(plan, None, n.arm)
                .first()
                .copied()
        });
        if let Some(parent) = parent {
            by_parent[parent.0 as usize].push(NodesId(at as u32));
        }
    }
    let children = |id: NodesId| by_parent[id.0 as usize].iter().copied();
    let standalone = |id| {
        ![Commandfor, Command, ContextPopover, Popover, Href]
            .into_iter()
            .any(|prop| has(id, prop))
    };
    let button = |id| {
        plan.node(id).node_type == NodeType::Control as u8
            && word(id, Type).as_deref() == Some("button")
            && standalone(id)
    };
    let visible = |id| {
        plan.node(id)
            .bindings
            .iter()
            .map(|b| plan.binding(b))
            .all(|b| {
                use exact_schema::StyleId;
                b.kind != BindingKind::Style
                    || ![StyleId::Display, StyleId::Appearance]
                        .iter()
                        .any(|style| b.id == *style as u16)
                    || all_closed_words(plan, &b, |s| s != "none")
            })
    };
    // Each link uses the menu in its nearest navigation entry. A loop can
    // have no links, or several links sharing one data-dependent menu.
    let route_of = |id: NodesId| {
        let n = plan.node(id);
        exact_apple_stamp::classify::ancestor_nodes(plan, n.parent, n.arm)
            .into_iter()
            .find(|&id| has(id, NavigationKey))
    };
    let contextual = |id: NodesId| {
        let n = plan.node(id);
        n.node_type == NodeType::Pressable as u8
            && has(id, Href)
            && word(id, AccessibilityRole).as_deref() == Some("link")
            && n.handlers
                .iter()
                .any(|h| plan.handler(h).event == EventKind::Contextmenu)
    };
    let contexts: Vec<_> = (0..plan.nodes.len())
        .map(|i| NodesId(i as u32))
        .filter(|&id| {
            last_prop(plan, &plan.node(id), ContextPopover)
                .is_some_and(|b| !all_closed_words(plan, &b, str::is_empty))
        })
        .map(|id| (id, route_of(id)))
        .collect();
    let menu = |id| {
        plan.node(id).node_type == NodeType::View as u8
            && has(id, Id)
            && word(id, Popover).as_deref() == Some("auto")
            && word(id, AccessibilityRole).as_deref() == Some("menu")
    };
    let expr = |id, prop| {
        last_prop(plan, &plan.node(id), prop).map(|p| plan.read_code(plan.code(p.expr)).0)
    };
    // A forwarded binding can retain the outer expression. A reference
    // written inside a repeat reads the same item through extra scopes.
    // In either case, check the evaluated target again at publication.
    let points_to = |id, prop, root| -> Option<bool> {
        let (_, invoker) = node_scope(plan, id)?;
        let (_, owner) = node_scope(plan, root)?;
        if !invoker.ends_with(&owner) {
            return Some(false);
        }
        let distance = (invoker.len() - owner.len()) as u64;
        let from = expr(id, prop)?;
        let to = expr(root, Id)?;
        if from == to {
            return Some(true);
        }
        if from.len() != to.len() {
            return Some(false);
        }
        use exact_plan::bytecode::instructions;
        for (a, b) in instructions(from).zip(instructions(to)) {
            let mut a = a.ok()?;
            let b = b.ok()?;
            if a.op == exact_plan::Opcode::LoadItem {
                a.args[0] = a.args[0].checked_sub(distance)?;
            }
            if a != b {
                return Some(false);
            }
        }
        Some(true)
    };
    // A menu and its header buttons may have separate "if" sites reading
    // the same guard. They must mount on the same branch of the same visit.
    let same_guard = |id: NodesId, root: NodesId| {
        let a = plan.node(id).arm;
        let b = plan.node(root).arm;
        if a == b {
            return true;
        }
        let (Some(a), Some(b)) = (a, b) else {
            return false;
        };
        let left = plan.region(plan.arm(a).region);
        let right = plan.region(plan.arm(b).region);
        left.kind == exact_plan::RegionKind::When
            && right.kind == left.kind
            && left.arm == right.arm
            && a.0 - left.arms.start == b.0 - right.arms.start
            && plan.code(left.subject) == plan.code(right.subject)
    };
    let names = |id, root| same_guard(id, root) && expr(id, Popovertarget) == expr(root, Id);
    let choice = |id, root| {
        let mut labels = children(id);
        let Some(label) = labels.next() else {
            return false;
        };
        button(id)
            && match word(id, AccessibilityRole).as_deref() {
                Some("menuitemradio") => has(id, AccessibilityChecked),
                Some("button" | "menuitem" | "menuitemcheckbox") => true,
                _ => false,
            }
            && (points_to(id, Popovertarget, root) == Some(true)
                || word(root, Id).is_some_and(|s| word(id, Popovertarget) == Some(s)))
            && word(id, Popovertargetaction).is_some_and(|s| is_popover_hide_action(&s))
            && plan
                .node(id)
                .handlers
                .iter()
                .any(|h| plan.handler(h).event == EventKind::Press)
            && plan.node(label).node_type == NodeType::Text as u8
            && plan.node(label).parent == Some(id)
            && labels.next().is_none()
    };
    let group_opener = |id| {
        let n = plan.node(id);
        let mut labels = children(id);
        // A pressable has no native button appearance. UIKit supplies its menu row.
        (button(id) || (n.node_type == NodeType::Pressable as u8 && standalone(id)))
            && n.bindings.iter().map(|b| plan.binding(b)).all(|b| {
                b.kind != BindingKind::Style
                    || b.id != exact_schema::StyleId::Display as u16
                    || all_closed_words(plan, &b, |s| s != "none")
            })
            && word(id, AccessibilityRole).as_deref() == Some("menuitem")
            && n.handlers.iter().next().is_none()
            && !has(id, Popovertargetaction)
            && labels.next().is_some_and(|label| {
                plan.node(label).node_type == NodeType::Text as u8
                    && plan.node(label).parent == Some(id)
            })
            && labels.all(|label| {
                plan.node(label).node_type == NodeType::Text as u8
                    && expr(label, AccessibilityElementsHidden)
                        == Some(
                            &[
                                exact_plan::Opcode::Bool as u8,
                                1,
                                exact_plan::Opcode::Return as u8,
                            ][..],
                        )
            })
    };
    let mut context_routes = std::collections::BTreeMap::new();
    for node in (0..plan.nodes.len()).map(|i| NodesId(i as u32)) {
        if menu(node) && children(node).any(menu) {
            *context_routes.entry(route_of(node)).or_insert(0usize) += 1;
        }
    }
    let context_items = |root: NodesId, inner: NodesId| -> Option<Vec<NodesId>> {
        let mut items = vec![root, inner];
        let mut opened = false;
        for parent in [root, inner] {
            let mut count = 0;
            for id in children(parent) {
                if id == inner {
                    continue;
                }
                if !button(id)
                    || !visible(id)
                    || !matches!(
                        word(id, AccessibilityRole).as_deref(),
                        Some("button" | "menuitem" | "menuitemcheckbox")
                    )
                {
                    return None;
                }
                let mut labels = children(id);
                let mut label = labels.next()?;
                if plan.node(label).node_type == NodeType::Image as u8 {
                    if plan.node(label).parent != Some(id) {
                        return None;
                    }
                    label = labels.next()?;
                }
                if plan.node(label).node_type != NodeType::Text as u8
                    || plan.node(label).parent != Some(id)
                    || labels.next().is_some()
                {
                    return None;
                }
                let n = plan.node(id);
                if n.handlers.iter().next().is_none() {
                    if opened
                        || parent != root
                        || n.parent != Some(root)
                        || has(id, Popovertargetaction)
                        || word(id, AccessibilityRole).as_deref() != Some("button")
                        || !points_to(id, Popovertarget, inner)?
                    {
                        return None;
                    }
                    opened = true;
                } else if !n
                    .handlers
                    .iter()
                    .any(|h| plan.handler(h).event == EventKind::Press)
                    || !word(id, Popovertargetaction).is_some_and(|s| is_popover_hide_action(&s))
                    || !points_to(id, Popovertarget, parent)?
                {
                    return None;
                }
                items.push(id);
                count += 1;
            }
            if count == 0 {
                return None;
            }
        }
        opened.then_some(items)
    };
    // Run the same placement rule as the mounted navigation bar. A button
    // inside a header that cannot be projected has no native anchor.
    struct Header<'a> {
        tree: &'a [Vec<NodesId>],
        read: &'a dyn Fn(NodesId) -> u32,
    }
    impl exact_schema::bars::Tree for Header<'_> {
        type Node = NodesId;
        fn children(&self, n: NodesId) -> Vec<NodesId> {
            self.tree[n.0 as usize].clone()
        }
        fn facts(&self, n: NodesId) -> u32 {
            (self.read)(n)
        }
    }
    let read = |n| {
        use exact_schema::bars::fact::{self, BarAttrs};
        let node = plan.node(n);
        fact::from_attrs(BarAttrs {
            node_type: NodeType::from_wire(node.node_type),
            role: word(n, AccessibilityRole).as_deref(),
            semantic_tag: word(n, SemanticTag).as_deref(),
            control_type: word(n, Type).as_deref(),
            has_popover: has(n, Popover),
            press: node
                .handlers
                .iter()
                .any(|h| plan.handler(h).event == EventKind::Press),
            opens: has(n, Popovertarget) || has(n, Commandfor),
            ..Default::default()
        })
    };
    let tree = Header {
        tree: &by_parent,
        read: &read,
    };
    for (at, node) in plan.nodes.iter().enumerate() {
        let root = NodesId(at as u32);
        if !has(root, Popover)
            || inactive_site(plan, root)
            || word(root, Popover).as_deref() != Some("auto")
            || word(root, AccessibilityRole).as_deref() != Some("menu")
            || node.node_type != NodeType::View as u8
        {
            continue;
        }
        if let Some(route) = route_of(root) {
            let mut nested = children(root).filter(|&id| menu(id));
            if let Some(inner) = nested.next() {
                let mut local = contexts
                    .iter()
                    .filter(|(_, r)| *r == Some(route))
                    .peekable();
                if nested.next().is_none()
                    && plan.node(inner).parent == Some(root)
                    && local.peek().is_some()
                    && local.all(|&(id, _)| {
                        contextual(id) && points_to(id, ContextPopover, root) == Some(true)
                    })
                    && context_routes.get(&Some(route)) == Some(&1)
                    && expr(root, Id) != expr(inner, Id)
                {
                    if let Some(items) = context_items(root, inner) {
                        accepted.extend(items);
                    }
                }
                continue;
            }
        }
        let (Some(route), Some(id_code)) = (route_of(root), expr(root, Id)) else {
            continue;
        };
        if !children(route).any(|id| id == root)
            || last_prop(plan, &node, Id).is_some_and(|b| all_closed_words(plan, &b, str::is_empty))
            || last_prop(plan, &plan.node(route), NavigationBar)
                .is_some_and(|b| !all_closed_words(plan, &b, |s| s != "none"))
            || children(route)
                .filter(|&child| expr(child, Id) == Some(id_code))
                .count()
                != 1
        {
            continue;
        }
        let Some(shape) = exact_schema::bars::header_bar(&tree, route, true) else {
            continue;
        };
        // The header shape above must hold for every mount. A conditional
        // or repeated heading can change which controls have a native slot.
        let mut header_nodes = vec![shape.header];
        let mut fixed = true;
        while let Some(id) = header_nodes.pop() {
            if NodeType::from_wire(plan.node(id).node_type).is_some_and(NodeType::is_metadata) {
                continue;
            }
            // A single optional search field has its own native slot. Showing it
            // does not move the menu button or change the heading.
            let optional_search = shape.search == Some(id)
                && plan.node(id).arm.is_some_and(|arm| {
                    let region = plan.region(plan.arm(arm).region);
                    region.kind == exact_plan::RegionKind::When
                        && region.parent == Some(shape.header)
                        && region.arm == plan.node(route).arm
                });
            let guarded_button = plan.node(id).arm != plan.node(route).arm
                && same_guard(id, root)
                && (has(id, Popovertarget)
                    || plan.node(id).parent.is_some_and(|p| has(p, Popovertarget)));
            if (plan.node(id).arm != plan.node(route).arm && !optional_search && !guarded_button)
                || !visible(id)
                || [Type, SemanticTag, AccessibilityRole, Commandfor]
                    .into_iter()
                    .any(|prop| has(id, prop) && word(id, prop).is_none())
            {
                fixed = false;
                break;
            }
            header_nodes.extend(children(id));
        }
        if !fixed
            || contexts.iter().any(|&(id, owner)| {
                (owner == Some(route) || owner.is_none() || !contextual(id))
                    && word(id, ContextPopover)
                        .is_none_or(|target| word(root, Id).is_none_or(|s| s == target))
            })
        {
            continue;
        }
        let mut actions = Vec::new();
        let mut groups = BTreeSet::new();
        if !children(root).all(|id| {
            actions.push(id);
            if choice(id, root) {
                return true;
            }
            if !group_opener(id) || plan.node(id).arm != node.arm {
                return false;
            }
            let mut targets = children(route).filter(|&n| menu(n) && names(id, n));
            let Some(group) = targets.next() else {
                return false;
            };
            if group == root
                || targets.next().is_some()
                || !groups.insert(group)
                || children(group).next().is_none()
            {
                return false;
            }
            actions.push(group);
            children(group).all(|child| {
                actions.push(child);
                choice(child, root)
            })
        }) || actions.is_empty()
        {
            continue;
        }
        let openers = shape
            .leading
            .into_iter()
            .chain(shape.trailing)
            .filter(|&id| {
                button(id)
                    && word(id, AccessibilityRole).as_deref() == Some("button")
                    && names(id, root)
                    && !has(id, Popovertargetaction)
                    && (!has(id, Id)
                        || !plan.bindings.iter().any(|b| {
                            b.kind == BindingKind::Prop
                                && b.id == NavigationBack as u16
                                && !all_closed_words(plan, &b, |name| {
                                    word(id, Id).is_some_and(|s| s != name)
                                })
                        }))
                    && plan.node(id).handlers.iter().next().is_none()
            })
            .collect::<Vec<_>>();
        if !openers.is_empty() {
            accepted.extend(openers);
            accepted.extend(actions);
            accepted.insert(root);
        }
    }
    accepted
}

fn check_uikit_nodes(
    plan: &Plan,
    select_control: bool,
    slider: bool,
    switch_control: bool,
    file_picker: bool,
    date_picker: bool,
    refusals: &mut Vec<IosAdmissionRefusal>,
) {
    // UIKit (`Host::Uikit`) does not present certain form controls, ARIA roles (`scene/tables/scene.json`),
    // or popovers outside alert dialogs and native bar menus.
    // Refuse them at `exact check ios` before launch (`P11`, `P13`, `P15`).
    let menu_nodes = bar_menu_nodes(plan);
    let mut alert_popover_targets = None;
    // A control already identified by the scene catalogue has more specific guidance.
    let catalogued: BTreeSet<_> = refusals
        .iter()
        .flat_map(|r| r.nodes.iter().copied())
        .collect();
    for (idx, node) in plan.nodes.iter().enumerate() {
        let node_id = NodesId(idx as u32);
        let role_binding = last_prop(plan, &node, PropId::AccessibilityRole);
        let mut refuse = |key: String, message: String, guidance: &str| {
            if inactive_site(plan, node_id) {
                return;
            }
            if let Some(r) = refusals.iter_mut().find(|r| r.key.as_ref() == Some(&key)) {
                if r.nodes.last() != Some(&node_id) {
                    r.nodes.push(node_id);
                }
            } else {
                refusals.push(IosAdmissionRefusal {
                    key: Some(key),
                    message,
                    guidance: Some(guidance.into()),
                    nodes: vec![node_id],
                    binding: None,
                });
            }
        };
        let control = node.node_type == NodeType::Control as u8;
        let mut control_refused_here = control && catalogued.contains(&node_id);
        let mut native_role = None;
        if control && !control_refused_here {
            let has_value_or_start = last_prop(plan, &node, PropId::Value).is_some()
                || last_prop(plan, &node, PropId::Start).is_some();
            let is_switch = role_binding
                .as_ref()
                .is_some_and(|b| all_closed_words(plan, b, |r| r == "switch"));
            let role_hint = is_switch.then_some("switch");
            let mut has_time = false;
            let mut bad_type: Option<String> = None;
            let type_ok = match last_prop(plan, &node, PropId::Type) {
                None => false,
                Some(tb) => all_closed_words(plan, &tb, |ty| {
                    let presented = ControlKind::from_parts(
                        NodeType::Control,
                        Some(ty),
                        role_hint,
                        has_value_or_start,
                    )
                    .and_then(|c| exact_scene::kind_of_schema(NodeType::Control, Some(c)))
                    .is_some_and(|k| {
                        // These controls and their implicit roles live in the native catalogue.
                        has_time |= k == exact_scene::Kind::Time;
                        let linked = match k {
                            exact_scene::Kind::Select => select_control,
                            exact_scene::Kind::Range => slider,
                            exact_scene::Kind::Switch => switch_control,
                            exact_scene::Kind::File => file_picker,
                            exact_scene::Kind::Date | exact_scene::Kind::Time => date_picker,
                            _ => return k.presented(exact_scene::Host::Uikit),
                        };
                        native_role = Some(k.role());
                        linked
                    });
                    if presented {
                        true
                    } else {
                        if bad_type.is_none() {
                            bad_type = Some(ty.to_owned());
                        }
                        false
                    }
                }),
            };
            if type_ok && has_time && !minute_picker_supported(plan, &node) {
                control_refused_here = true;
                refuse(
                    "host.ios.time-precision".into(),
                    "UIKit time inputs use minute precision and same-day bounds".into(),
                    "use HH:mm, omit step, and specify constant min and max in chronological order",
                );
            }
            if !type_ok {
                control_refused_here = true;
                let kind_name = if is_switch {
                    "Switch".to_owned()
                } else {
                    bad_type.unwrap_or_else(|| "checkbox".to_owned())
                };
                refuse(
                    format!("host.ios.unpresented-control.{kind_name}"),
                    format!("iOS (UIKit) does not yet present native `{kind_name}` form controls"),
                    "use a styled pressable toggle/control or target `macos` / `web`",
                );
            }
        }
        if !control_refused_here {
            if let Some(ref rb) = role_binding {
                let presented = |role: exact_scene::Role| {
                    if matches!(
                        role,
                        exact_scene::Role::Combobox | exact_scene::Role::Slider
                    ) {
                        native_role == Some(role)
                    } else {
                        role.presented(exact_scene::Host::Uikit)
                    }
                };
                let closed = exact_core_plan::closed_string_words(plan, rb, |raw| {
                    match exact_scene::Role::authored(raw) {
                        Ok(Some(role))
                            if !presented(role)
                                || (matches!(
                                    role,
                                    exact_scene::Role::Menu
                                        | exact_scene::Role::Menuitem
                                        | exact_scene::Role::Menuitemradio
                                        | exact_scene::Role::Menuitemcheckbox
                                ) && !menu_nodes.contains(&node_id)) =>
                        {
                            let name = role.name();
                            refuse(
                                format!("host.ios.unpresented-role.{name}"),
                                format!("iOS (UIKit) does not present `role=\"{name}\"` (see `scene/tables/scene.json`)"),
                                &format!("remove `role=\"{name}\"` or use a UIKit-presented role from `scene/tables/scene.json`"),
                            );
                        }
                        Ok(_) => {}
                        Err(err) => refuse(
                            "host.ios.invalid-role".into(),
                            format!("iOS (UIKit) refuses invalid `role=\"{raw}\"`: {err}"),
                            "use a valid UIKit-presented role from `scene/tables/scene.json`",
                        ),
                    }
                });
                if !closed {
                    refuse(
                        "host.ios.unproven-role".into(),
                        "iOS (UIKit) requires a closed set of known `role` values at admission".into(),
                        "use a literal or closed conditional of UIKit-presented roles from `scene/tables/scene.json`",
                    );
                }
            }
        }
        let has_popover = last_prop(plan, &node, PropId::Popover).is_some();
        let is_alertdialog = role_binding
            .as_ref()
            .is_some_and(|b| all_closed_words(plan, b, is_alertdialog_role));
        let unpresented_popover_root = uikit_refuses_popover_root(has_popover, is_alertdialog);
        let mut unpresented_popover_cmd = false;
        if let Some(cmd_b) = last_prop(plan, &node, PropId::Command) {
            let closed = exact_core_plan::closed_string_words(plan, &cmd_b, |cmd| {
                unpresented_popover_cmd |= is_popover_command(cmd);
            });
            if !closed {
                unpresented_popover_cmd = true;
            }
        }
        let unpresented_popover_target =
            if let Some(pt_b) = last_prop(plan, &node, PropId::Popovertarget) {
                let has_commandfor = last_prop(plan, &node, PropId::Commandfor).is_some();
                let action_is_hide = last_prop(plan, &node, PropId::Popovertargetaction)
                    .is_some_and(|b| all_closed_words(plan, &b, is_popover_hide_action));
                let targets = alert_popover_targets
                    .get_or_insert_with(|| collect_alertdialog_popover_targets(plan));
                let target_ok = node_scope(plan, node_id).is_some_and(|(b_root, b_arms)| {
                    all_closed_words(plan, &pt_b, |target| {
                        targets.iter().any(|(id, (r_root, r_arms))| {
                            id == target && *r_root == b_root && b_arms.ends_with(r_arms)
                        })
                    })
                });
                !uikit_admits_popover_close(has_commandfor, action_is_hide, target_ok)
            } else {
                false
            };
        if unpresented_popover_cmd
            || (!menu_nodes.contains(&node_id)
                && (unpresented_popover_root || unpresented_popover_target))
        {
            refuse(
                    "host.ios.unpresented-popover".into(),
                    "UIKit presents popovers only as alert dialogs or supported navigation bar and link menus".into(),
                    "use a `<dialog>` with `command=\"show-modal\"` / `\"close\"` or a native `<select>` menu",
                );
        }
    }
}

#[cfg(test)]
#[path = "admit_tests.rs"]
mod tests;
