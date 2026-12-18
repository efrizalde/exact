//! The asynchronous slice is held to Engine::deliver until LLP 1172.011 step 3a.
pub(crate) use crate::expr::expr;
use crate::expr::{lower, Scope};
use crate::mode;
use crate::projection::props;
use crate::{active, census::Census, plan::Plan, projection::Page};
use exact_kernel_style::{NodeType, PropId, StyleId};
use exact_plan::{ArmsId, BindingKind, Code, NodesId, RegionKind};
type Checked<T> = Result<T, String>;
#[path = "range-rows.rs"]
pub(crate) mod range_rows;
#[path = "view-arms.rs"]
mod view_arms;
pub(crate) fn quote(s: &str) -> String {
    crate::sanitize::escape_inline_script(&serde_json::to_string(s).unwrap())
}
pub(crate) fn link_color(plan: &Plan, b: &exact_plan::BindingsRow, tag: &str) -> bool {
    b.id == exact_kernel_style::StyleId::TextColor as u16
        && tag == "a"
        && !matches!(
            crate::lowering::lower(plan, b.expr).map(|e| e.value),
            Ok(crate::lowering::Expr::Text(_))
        )
}
pub(crate) fn live(plan: &Plan, snapshot: bool) -> bool {
    !snapshot
        && (independent_live(plan)
            || crate::window_mode::enabled(plan)
            || extended_events(plan) && !active::form(plan))
}
fn extended_events(plan: &Plan) -> bool {
    crate::active::events::extended_events(
        plan.view_nodes().map(|(_, node)| node),
        plan.view_handlers().map(|h| h.event),
    )
}
fn independent_turns(plan: &Plan) -> bool {
    !plan.component_defs.is_empty()
        || !plan.mutations.is_empty()
        || plan.facts.replies.enabled()
        || !plan.resource_pages.is_empty()
        || crate::list_window::enabled(plan)
        || crate::web_persist::has_persisted_slots(plan)
        || crate::app_data::esm::enabled(plan)
        || plan.facts.modules.file_picker
        || crate::derive::needs_transaction(plan)
        || crate::mode::changing(plan)
        || props::live(plan)
        || !crate::wall_time::elements(plan).is_empty()
        || crate::projection::nodes::discrete_control(plan)
        || crate::projection::nodes::controlled(plan)
            && (!plan.resources.is_empty()
                || (!plan.handlers.is_empty() || !plan.timers.is_empty())
                    && !crate::active::admits_text_plan(plan))
        || crate::commands::enabled(plan)
        || plan
            .view_handlers()
            .any(|h| crate::events::key_record(plan, &h))
        || crate::drawing::Drawings::any_surface(plan)
        || crate::active::events::hover(plan)
        || crate::admission::clock::enabled(plan)
        || crate::admission::clock::action_clock(plan)
        || !plan.list_maxima.is_empty()
            && crate::active::writable(plan)
                .iter()
                .any(|&id| crate::list_maximum::contains(plan, plan.slots[id as usize].ty))
        || active::changing_regions(plan)
}
pub(crate) fn ordinary_live(plan: &Plan) -> bool {
    independent_live(plan) || extended_events(plan)
}
fn independent_live(plan: &Plan) -> bool {
    independent_turns(plan)
        || !plan.resources.is_empty()
        || crate::routes::enabled(plan)
        || crate::active::events::reach::enabled(plan)
}
/// Whether the page runs each action as a transactional turn (several writes, forced refreshes,
/// failures with a reason): mutations, deadlines, list edges, GraphQL reads and web sign-in.
pub(crate) fn transactional(plan: &Plan) -> bool {
    *plan
        .facts
        .transactional
        .get_or_init(|| transactional_fact(plan))
}
pub(crate) fn shadow_binding(b: &exact_plan::BindingsRow) -> bool {
    b.kind == BindingKind::Style && b.id == exact_kernel_style::StyleId::BoxShadow as u16
}
pub(crate) fn has_live_style(plan: &Plan) -> bool {
    plan.view_bindings().any(|b| {
        crate::bindings::styles::live_choice(plan, &b) || crate::bindings::live_length(plan, &b)
    })
}
fn transactional_fact(plan: &Plan) -> bool {
    // Components, mutations and page requests need turns without scanning command roots.
    independent_turns(plan)
        || crate::height_drag::releases(plan)
        || plan.facts.local_style_turn()
        || crate::window_mode::enabled(plan)
        || extended_events(plan)
        || (crate::projection::nodes::controlled(plan) && !crate::control::admission::outside(plan))
        || sources::platforms(plan)
        || crate::admission::auth::declared(plan)
        || sources::keyed(plan)
        || plan
            .resources
            .iter()
            .any(|r| sources::graphql(plan).any(|name| name == plan.str(r.source)))
        || plan
            .slots
            .iter()
            .any(|s| s.owner.is_some() && sources::delayed(plan, s))
        || plan.view_handlers().any(|h| {
            matches!(
                h.event,
                exact_plan::EventKind::Reachend | exact_plan::EventKind::Navigate
            )
        })
}
pub(crate) use crate::mutation::guarded;
#[path = "sources.rs"]
pub(crate) mod sources;
pub(crate) use sources::decode;
pub(crate) fn key_expr(plan: &Plan, code: Code, scope: &Scope) -> Checked<String> {
    let value = lower(plan, code, scope)?;
    Ok(if guarded(plan, Some(code)) {
        plan.facts.expr_finite.set(true);
        format!("finite({value},'key')")
    } else {
        value
    })
}
pub(crate) fn children(
    plan: &Plan,
    parent: Option<NodesId>,
    arm: Option<ArmsId>,
    census: &mut Census,
) -> Checked<String> {
    view(plan, parent, arm, census, false)
}

pub(crate) fn repeat_keys_qualified(plan: &Plan, instances: bool, session_selection: bool) -> bool {
    if session_selection && !plan.component_uses.is_empty() {
        return true;
    }
    let joined = crate::routes::joined(plan);
    if joined && !crate::expr::indexed(plan) {
        instances
    } else {
        crate::bindings::scoped(plan)
            || plan.component_def_frames.iter().any(|df| df.slots.len > 0)
            || plan
                .slots
                .iter()
                .any(|s| s.owner.is_some() && (joined || sources::delayed(plan, s)))
    }
}

pub(crate) fn view(
    plan: &Plan,
    parent: Option<NodesId>,
    arm: Option<ArmsId>,
    census: &mut Census,
    instances: bool,
) -> Checked<String> {
    let mut scope = arm.map(|a| Scope::at_arm(plan, a)).unwrap_or_default();
    scope.turns = census.development || transactional(plan);
    scope.guarded_resource = !scope.turns && crate::expr::dataset::guarded_dataset_resources(plan);
    scope.flat = plan.facts.flat_view.get();
    scope.instances = scope.flat && instances;
    scope.qualified_keys = repeat_keys_qualified(plan, instances, census.session_selection);
    let split = crate::routes::split::active(plan, census);
    scope.root_text = scope.instances && !split && arm.is_none() && range_rows::root_text(plan);
    nested(plan, parent, arm, census, &scope, split)
}

pub(crate) use crate::resource_heading::{navigation_shell, outlet_key, pane_inputs};

fn nested(
    plan: &Plan,
    parent: Option<NodesId>,
    arm: Option<ArmsId>,
    census: &mut Census,
    scope: &Scope,
    split: bool,
) -> Checked<String> {
    let mut rows = vec![];
    let ink_reach = plan
        .facts
        .ink_boundaries
        .get_or_init(|| mode::ink_reach(plan))
        .as_ref()
        .map_err(Clone::clone)?;
    let prefix = census.fragment_mode.as_deref().unwrap_or("--exact-mode-");
    let ink = &format!("{prefix}c");
    let outlet_code = outlet_key(plan);
    let outlet_literal =
        outlet_code.and_then(|code| crate::routes::split::literal_value(plan, code));
    let outlet = outlet_code.map_or(Ok(String::new()), |code| expr(plan, code))?;
    let document_root = crate::bindings::containing_node(plan, parent, arm).is_none();
    for (id, node) in plan.nodes_at(parent, arm) {
        if crate::tx_opt::is_unconditional_static_keep(
            plan,
            id,
            census.development,
            census.region_template,
        ) {
            rows.push((node.order, format!("{{key:'n{id}',keep:1}}")));
            continue;
        }
        let shape = plan
            .facts
            .shapes
            .get()
            .and_then(|shapes| shapes.site(id).map(|site| (shapes, site)));
        let (row_plan, node_scope) =
            crate::binding_elide::enter_row(plan, id, shape.is_some(), scope, census.development)?;
        let inner_scope = node_scope.as_ref().unwrap_or(scope);
        let node_site = id;
        let row_markup = crate::markup::row::children(plan, census, id, scope);
        let node_id = NodesId(id as u32);
        let retained_modes = mode::retained(plan);
        let folded = crate::mode::folded(plan, node_id);
        let boundary = folded.is_none() && mode::has_pin(plan, node_id);
        let (mode, tuples) = match folded {
            Some(tuple) => (String::new(), [tuple].into()),
            None => crate::mode::view_mode(plan, node_id, scope)?,
        };
        census.take(
            format!("node:{id}"),
            crate::active::events::reach::admit(plan, id),
            (),
        );
        let element_result = crate::projection::nodes::plan_element_in(plan, &node, Some(scope));
        let invalid_element = element_result.is_err();
        let (element, namespace) = census.take(
            format!("node:{id}"),
            element_result,
            ("div".into(), crate::projection::nodes::HTML),
        );
        let heading = census.take(
            format!("node:{id}"),
            crate::resource_heading::heading_tag(plan, &node, scope),
            None,
        );
        let tag = heading.as_deref().unwrap_or(&element);
        let text = |n: &exact_plan::NodesRow| n.node_type == NodeType::Text as u8;
        let run = text(&node) && mode::parent(plan, &node).is_some_and(|p| text(&plan.node(p)));
        let tag = match run {
            true => crate::projection::nodes::inline_run(
                tag,
                node.bindings.iter().any(|b| {
                    let b = plan.binding(b);
                    b.kind == BindingKind::Prop && b.id == PropId::Href as u16
                }),
            ),
            false => tag,
        };
        census.input |= (tag == "input" && node.node_type != NodeType::Control as u8
            || matches!(tag, "select" | "input")
                && node
                    .handlers
                    .iter()
                    .any(|id| plan.handler(id).event == exact_plan::EventKind::Input))
            && node.handlers.len <= 1;
        census.events_multiple |= node.handlers.len > 1;
        let pressable = node.node_type == NodeType::Pressable as u8 && tag == "button";
        let editable_button = census.edit_scripts.is_some()
            && census.fragment.is_none()
            && tag == "button"
            && mode::style(plan, &node, StyleId::Appearance).is_some();
        census.editable_button_layout |= editable_button;
        let implicit_button = editable_button || shape.is_some() && tag == "button";
        let (mut attrs, mut text, mut press, mut inert) =
            (vec![], None, "null".to_string(), String::new());
        crate::projection::nodes::input_attributes(plan, node_id, tag, |name, value| {
            attrs.push(format!("'{name}':'{value}'"));
        });
        if tag == "textarea" && props::has_prop(plan, id, PropId::Markup) {
            attrs.push("'data-exact-editor':''".into());
        }
        let mut style_parts = crate::bindings::styles::Parts::default();
        let (mut split_key, mut split_width) = (None, None);
        let mut always_shown = false;
        let (mut presentation, mut modal_key) = (None, String::from("''"));
        if let Some(name) = census.pointer.marker(id as u32) {
            let marker =
                shape.map_or_else(|| id.to_string(), |(_, site)| format!("s[{}]", site.level));
            attrs.push(format!("'{name}':{marker}"));
        }
        let mut pin = String::new();
        if boundary && !mode::attached(plan, node_id) {
            if crate::window_mode::managed_pins(plan) {
                census.mode_children = true;
                let mode =
                    if crate::window_mode::floating_pins(plan) && mode::fixed_pin(plan, node_id) {
                        census.view_functions.constant(&mode, None)
                    } else {
                        mode
                    };
                pin = format!(",mode:{mode}");
            } else {
                attrs.push(format!("'data-exact-mode':{mode}"));
            }
        }
        let pins = crate::mode::attached_children(plan, node_id)
            .into_iter()
            .map(|child| {
                let (tuple, _) = crate::mode::compose(plan, child, scope)?;
                Ok(format!("['n{}'+k,{tuple}]", child.0))
            })
            .collect::<Checked<Vec<_>>>()?;
        let pins = if pins.is_empty() {
            String::new()
        } else {
            census.mode_children = true;
            let inputs = crate::bindings::inputs(plan, crate::mode::inputs(plan, node_id), scope)?;
            let body = format!("[{}]", pins.join(","));
            let value =
                crate::bindings::keep(plan, scope, &format!("'p{id}'"), inputs, &body, census);
            format!(",pins:{value}")
        };
        if plan.facts.authored_tab_keys.contains(&(id as u32)) {
            attrs.push("'data-exact-key':''".into());
        }
        if scope.instances && plan.router.is_some() && crate::routes::entry_frame(plan, &node) {
            attrs.push("'data-route-frame':k".into());
        }
        let mut scroll_frame = String::new();
        let default_css = crate::projection::nodes::default_css(
            NodeType::from_wire(node.node_type).ok_or("node kind beyond the schema")?,
            mode::style(plan, &node, StyleId::OverflowY).is_some(),
        );
        if !default_css.is_empty() {
            style_parts.static_css.push(quote(default_css));
        }
        if node.node_type == NodeType::Head as u8 {
            attrs.push("'data-head':true".into());
        }
        crate::sdui::publish::push_surface_attr(plan, node_site, &mut attrs);
        let demand = &ink_reach[id];
        let has_color = mode::style(plan, &node, StyleId::TextColor)
            .is_some_and(|b| crate::projection::nodes::keep_style(tag, b.id, b.written));
        let implied = demand.reads && !has_color;
        let fallback = if pressable { "unset" } else { "revert-layer" };
        let mut base = String::new();
        if pressable {
            attrs.push("type:\"button\"".into());
            let reset = crate::projection::RESET;
            base.push_str(if implied {
                reset.strip_suffix("color:inherit;").unwrap()
            } else {
                reset
            });
        }
        if demand.pin {
            attrs.push(format!("'data-exact-ink':{}", quote(fallback)));
            base.push_str(&mode::boundary_ink(plan, &tuples, ink, fallback, census));
        } else if implied {
            base.push_str(&format!("color:var({ink},{fallback});"));
        }
        if !base.is_empty() {
            style_parts.static_css.push(quote(&base));
        }
        let img_auto = crate::img_dims::auto_css(plan, id, tag);
        if !img_auto.is_empty() {
            style_parts.static_css.push(quote(img_auto));
        }
        let style_prefix_len = style_parts.static_css.len();
        let omitted_color = census.paint.is_some()
            && census
                .sites
                .get(id)
                .is_some_and(|site| crate::paint_edit::direct_omitted_color(site).is_some());
        let style_site = crate::bindings::styles::Site {
            scope: inner_scope,
            tuples: &tuples,
            tag,
            ink,
            demand,
            node_site,
            shaped: shape.is_some(),
            declares_defaults: heading.is_some() || pressable,
            omitted_color,
            root_background: parent.is_none(),
            document_root,
        };
        let label = range_rows::plain_label(plan, node_id, tag);
        for id in node.bindings.iter().chain(label.map(|l| l.text)) {
            let b = plan.binding(id);
            if props::inert_binding(&b)
                || label.is_some_and(|l| l.omits(&b))
                || crate::markup::row::source_binding(row_markup.is_some(), &b)
            {
                census.record(format!("binding {}", id.0), "script");
                continue;
            }
            let site = format!("binding:{}", id.0);
            let emitted = (|| -> Checked<()> {
                if invalid_element && b.id == PropId::ImageSource as u16 {
                    return Ok(());
                }
                // Only the projection that uses the value registers its retained factory.
                let read =
                    |census: &mut Census| census.expression(plan, b.expr, inner_scope, &site);
                let keep = |census: &mut Census, value: String| {
                    if shape.is_some()
                        || crate::leaf_updates::row_covers_value(plan, scope, node_id, &b)?
                    {
                        Ok(value)
                    } else {
                        crate::bindings::value(plan, b.expr, inner_scope, id, value, census)
                    }
                };
                if b.kind == BindingKind::Style {
                    style_site.binding(plan, id, &b, census, &mut style_parts, &mut attrs)?;
                } else if b.kind == BindingKind::Prop {
                    let prop = PropId::from_wire(b.id).ok_or("unknown property")?;
                    if split
                        && prop == PropId::NavigationSplit
                        && crate::routes::split::bound_width(plan, node_site)
                    {
                        let raw = read(census);
                        split_width = Some(keep(census, raw)?);
                    }
                    crate::routes::split::push_placeholder_attr(
                        split, plan, node_site, prop, &mut attrs,
                    );
                    if (prop == PropId::Destructive
                        && census
                            .unreachable_destructive
                            .contains(&NodesId(node_site as u32)))
                        || split && crate::routes::split::owns_property(plan, node_site, prop)
                        || crate::routes::split::default_binding(plan, prop, b.expr)
                    {
                        return Ok(());
                    }
                    if prop == PropId::NavigationPresentation
                        && crate::routes::split::owns_modal_presentation(plan, node_site)
                    {
                        let raw = read(census);
                        presentation = Some(keep(census, raw)?);
                        return Ok(());
                    }
                    let head = (node.node_type == NodeType::Head as u8)
                        .then(|| crate::head::field(prop))
                        .flatten();
                    let nav = matches!(prop, PropId::NavigationKey | PropId::NavigationBack);
                    let inert_key = prop == PropId::NavigationKey
                        && !outlet.is_empty()
                        && crate::routes::split::pane(plan, node_site);
                    let controlled =
                        || crate::projection::nodes::needs_control(plan, node_site, &node);
                    if head.is_none()
                        && !inert_key
                        && (nav
                            && (document_root && crate::routes::has_pattern_shell(plan)
                                || crate::routes::joined(plan)
                                || census.development && plan.router.is_some()
                                || crate::routes::has_navigate_handler(plan))
                            || prop == PropId::Value && tag == "select" && !controlled()
                            || prop == PropId::SemanticTag
                            || matches!(
                                prop,
                                PropId::NativeViewModuleName | PropId::NativeViewProps
                            ) && plan.facts.modules.admits_view(plan, &node)
                            || prop == PropId::ListRows && node.node_type == NodeType::List as u8
                            || prop == PropId::Type && matches!(tag, "progress" | "select")
                            || heading.is_some()
                                && matches!(
                                    prop,
                                    PropId::AccessibilityRole
                                        | PropId::AccessibilityHeadingLevel
                                        | PropId::FontShorthand
                                ))
                    {
                        return Ok(());
                    }
                    let inert_prop =
                        matches!(props::disposition(prop), props::Disposition::Inert(_));
                    if props::dataset(&b) {
                        let (value, errors) =
                            crate::expr::dataset::collect_dataset(plan, b.expr, scope);
                        for why in errors {
                            census.refuse(&site, why);
                        }
                        if !census.refusals.keys().any(|(owner, _, _)| owner == &site) {
                            attrs.push(format!("...{}", keep(census, value)?));
                        }
                        return Ok(());
                    }
                    let value = match (shape, prop) {
                        (Some(_), PropId::TestId) => "s[4]".into(),
                        (Some((shapes, site)), PropId::Text) => {
                            shapes.text(site, census.development)
                        }
                        _ if inert_prop => String::new(),
                        _ => read(census),
                    };
                    if census.refusals.keys().any(|(owner, _, _)| owner == &site) {
                        return Ok(());
                    }
                    if let Some(field) = head {
                        attrs.push(format!("'data-head-{field}':{}", keep(census, value)?));
                    } else if inert_key {
                        if let Some(index) = crate::route_scroll::frame(plan, b.expr, scope) {
                            scroll_frame = format!(",scrollFrame:items[{index}][0]");
                        }
                        let value = keep(census, value)?;
                        inert = format!(",inert:{value}!=={outlet}");
                        always_shown = outlet_literal.is_some_and(|key| {
                            crate::routes::split::literal_value(plan, b.expr) == Some(key)
                        });
                        if split {
                            attrs.push(format!("'data-route-top':{value}==={outlet}"));
                            modal_key = value.clone();
                            if crate::routes::split::pane_width(plan, node_site, &mut attrs) {
                                split_key = Some(value.clone());
                            }
                        }
                        if crate::routes::joined(plan) && !split && split_key.is_none() {
                            attrs.push(crate::routes::pane_attr(
                                plan,
                                node_site,
                                &format!("{value}!=={outlet}"),
                            ));
                        }
                    } else if prop == PropId::Text {
                        text = Some(keep(census, value)?);
                    } else if !(prop == PropId::AccessibilityRole
                        && ((pressable || implicit_button && !b.written) && value == r#""button""#
                            || node.node_type == NodeType::Control as u8
                                && value == r#""progressbar""#)
                        || props::omitted(prop, &value)
                            && !(prop == PropId::Checked && controlled()))
                    {
                        let expr = props::expression_scoped(
                            plan,
                            node_site,
                            prop,
                            b.expr,
                            &value,
                            tag,
                            namespace,
                            scope,
                            || keep(census, value.clone()),
                        )?;
                        if tag == "img" && prop == PropId::Loading {
                            attrs.insert(0, expr);
                        } else {
                            attrs.push(expr);
                        }
                    }
                } else {
                    return Err("resource binding projection".into());
                }
                Ok(())
            })();
            census.take(&site, emitted, ());
            if census.refusals.keys().any(|(owner, _, _)| owner == &site) {
                continue;
            }
            let key = format!("binding {}", id.0);
            if !census.drops(&key) {
                census.record(key, "script");
            }
        }
        let control = crate::control::row_kind(plan, id, &node);
        if crate::control::readonly(plan, id, &node) {
            attrs.push("readonly:''".into());
        }
        let crate::bindings::styles::Parts {
            static_css: styles,
            live_css: mut live_style_pairs,
            declared,
            tokens,
            link_ink,
            paint_parts,
        } = style_parts;
        live_style_pairs.sort_by_key(|(style_id, _)| *style_id);
        let live_styles: Vec<String> = live_style_pairs.into_iter().map(|(_, s)| s).collect();
        if census.control_paint.contains_key(&id) {
            attrs.push(format!("'data-exact-control':'{id}'"));
        }
        let layout = census
            .layout_defaults
            .mark(tag, heading.is_some(), pressable, declared);
        if let Some(marker) = layout.filter(|_| !editable_button) {
            attrs.push(format!("'data-exact-layout':'{marker}'"));
        }
        let kind = props::literal(plan, id, PropId::Type);
        if control == 1
            && kind.as_deref() == Some("checkbox")
            && !props::has_prop(plan, id, PropId::Checked)
        {
            attrs.push("checked:null".into());
        }
        if props::stepped_range(plan, id) {
            attrs.retain(|a| !a.starts_with("min:"));
            attrs.insert(0, format!("min:{}", props::range_min(plan, id, scope)?));
        }
        if kind.as_deref() == Some("range") {
            attrs.sort_by_key(|a| usize::from(a.starts_with("value:")));
        }
        let mut choice = String::new();
        if let Some(site) = census.sites.get_mut(id) {
            if editable_button {
                site["button_layout"] = serde_json::json!(layout);
            }
            if let Some(selection) =
                crate::provenance::selection_expression(plan, &census.selections, id, scope)?
            {
                if retained_modes {
                    choice = format!(",selection:()=>{selection}");
                } else {
                    attrs.push(format!("'data-selection':{selection}"));
                }
            }
            if let Some(tuple) = folded.filter(|_| !tokens.is_empty() && retained_modes) {
                site["tuple"] = crate::mode::words(plan, tuple).join(" ").into();
            }
            site["site"]["tokens"] = serde_json::json!(tokens.into_iter().collect::<Vec<_>>());
            let id_expr =
                shape.map_or_else(|| id.to_string(), |(_, site)| format!("s[{}]", site.level));
            attrs.push(format!("'data-site':{id_expr}"));
            let mut css = String::new();
            let mut parts = Vec::new();
            let mut paint_parts = paint_parts.into_iter().peekable();
            for (index, part) in styles.iter().enumerate() {
                if let Ok(part) = serde_json::from_str::<String>(part) {
                    let start = css.len();
                    css.push_str(&part);
                    if let Some((binding, _)) = paint_parts.next_if(|(_, part)| *part == index) {
                        parts.push((binding, start..css.len()));
                    }
                }
            }
            if let Some(paint) = &mut census.paint {
                paint.record(
                    id,
                    crate::paint_edit::Record {
                        css: css.clone(),
                        parts,
                    },
                    omitted_color,
                );
            }
            census.styles.insert(id, css);
            let suffix = link_ink.into_iter().chain(live_styles).collect::<Vec<_>>();
            attrs.push(format!(
                "style:{}",
                if suffix.is_empty() {
                    "''".into()
                } else {
                    suffix.join("+")
                }
            ));
        } else {
            crate::css_sheet::Sheet::emit_js_style_attrs(
                plan,
                id,
                tag,
                census,
                styles,
                style_prefix_len,
                live_styles,
                link_ink.is_some(),
                &mut attrs,
            );
        }
        let mut handlers = Vec::new();
        let mut mounted_action = None;
        let node_site = exact_plan::NodesId(id as u32);
        for id in node.handlers.iter() {
            let h = plan.handler(id);
            if plan.facts.cold_region.is_some() && h.event == exact_plan::EventKind::Navigate {
                continue;
            }
            if crate::routes::input(plan)
                && tag == "a"
                && crate::snapshot::navigation(plan, node_site, true)
            {
                let key = format!("handler {}", id.0);
                if !census.drops(&key) {
                    census.record(key, "markup");
                }
                census.emitted_handlers += 1;
                continue;
            }
            let site = format!("handler:{}", id.0);
            let gesture = matches!(
                h.event,
                exact_plan::EventKind::Press | exact_plan::EventKind::Submit
            ) && !crate::control::gesture_values::slots(plan).is_empty();
            let mut action_scope = scope.clone();
            action_scope.gesture = gesture;
            let (mut body, captures_row) =
                if let Some((_def_id, action_idx)) = plan.component_action_prop(h.action) {
                    let count = plan.action(h.action).params.len;
                    let pass = (0..count)
                        .map(|i| format!("p{i}"))
                        .collect::<Vec<_>>()
                        .join(",");
                    (format!("$f[{action_idx}]({pass});"), false)
                } else {
                    crate::commands::handler_body(plan, census, &action_scope, &h, node_site, &site)
                };
            use exact_plan::EventKind::{Intersect, Reachstart};
            let in_window = match h.event {
                Reachstart => crate::list_window::pitch(plan, node_site).is_some(),
                Intersect => crate::list_window::owns_intersection(plan, &node),
                _ => false,
            };
            let event = match crate::active::events::admit_for(h.event, in_window) {
                Ok(mut event)
                    if node.node_type == NodeType::Image as u8
                        && h.event == exact_plan::EventKind::Error =>
                {
                    event.carried = crate::active::events::Carried::ImageError;
                    event
                }
                Ok(event) => {
                    if node.node_type == NodeType::Control as u8 {
                        let kind = props::literal(plan, node_site.0 as usize, PropId::Type)
                            .unwrap_or_default();
                        crate::active::events::on_control(event, &kind)
                    } else {
                        event
                    }
                }
                Err(why) => {
                    census.refuse(&site, why);
                    continue;
                }
            };
            if tag == "a" && plan.router.is_some() {
                if plan.facts.route_options.client_shell && h.event == exact_plan::EventKind::Press
                {
                    body.insert_str(0, "if(!e.button&&!e.metaKey&&!e.ctrlKey&&!e.shiftKey&&!e.altKey&&e.target?.closest('a[href]:not([target],[download])')?.origin===location.origin)e.preventDefault();");
                } else if census.development && !plan.facts.route_options.client_shell {
                    body.insert_str(0, "e.preventDefault();");
                }
            }
            let routed_input =
                scope.instances && plan.facts.route_inputs.contains(&(id.0 as usize));
            let extra = crate::active::events::extended(h.event);
            if plan.view_event_name(&h).is_none()
                && (extra
                    || matches!(
                        h.event,
                        exact_plan::EventKind::Press | exact_plan::EventKind::Input
                    ))
            {
                let authored = h.args.len as usize;
                let count = (plan.action(h.action).params.len as usize)
                    .checked_sub(authored)
                    .ok_or("event arguments exceed action parameters")?;
                let values = crate::active::events::arguments(
                    event,
                    count,
                    event.carried == crate::active::events::Carried::Scroll
                        && crate::list_window::pitch(plan, node_site).is_some(),
                )?;
                let prefix = values
                    .iter()
                    .enumerate()
                    .skip(usize::from(routed_input))
                    .map(|(i, v)| format!("const p{}={v};", authored + i))
                    .collect::<String>();
                body = prefix + &body;
            }
            if routed_input {
                body = crate::control_emission::routed_payload(h.args.len, &body);
            }
            let mode_arg = crate::window_mode::argument(plan);
            press = if let Some((shapes, _)) = shape {
                mounted_action = Some(shapes.action(&h, &body, mode_arg));
                "shapeDoor".into()
            } else {
                body = crate::expr::event_arguments(plan, census, &action_scope, &h, &site, body);
                if !(census.development || transactional(plan)) {
                    if scope.guarded_resource
                        || guarded(plan, None)
                        || crate::mutation::can_cycle_gates(plan)
                        || crate::routes::visit_state(plan)
                        || scope.instances
                            && crate::routes::wrap_direct_handlers(plan, census.development)
                    {
                        // The control writer settles a field whose edit this turn refuses.
                        format!("e=>{{e.stopPropagation();turn(({mode_arg})=>{{{body}}})}}")
                    } else {
                        format!("e=>{{e.stopPropagation();{}gates();render()}}", body)
                    }
                } else {
                    let turn = format!("turn(({mode_arg})=>{{{body}}})");
                    let control_result = matches!(
                        h.event,
                        exact_plan::EventKind::Input | exact_plan::EventKind::Change
                    ) && !crate::control::admission::outside(plan);
                    if control_result {
                        crate::control::admission::writer();
                    }
                    let turn = crate::commands::menu_turn(plan, h.event, turn);
                    let stop = if crate::commands::handles_key(plan, &h) {
                        ""
                    } else {
                        "e.stopPropagation();"
                    };
                    format!(
                        "e=>{{{stop}{}{turn}}}",
                        if control_result
                            || matches!(
                                h.event,
                                exact_plan::EventKind::Reachstart
                                    | exact_plan::EventKind::Reachend
                                    | exact_plan::EventKind::Hover
                            )
                        {
                            "return "
                        } else {
                            ""
                        }
                    )
                }
            };
            if captures_row {
                press = format!("(($ids)=>{press})($ids.slice())");
            }
            press = crate::modules::handler(plan, &h, event, press)?;
            if node.handlers.len > 1 {
                handlers.push(format!(
                    "{{press:{press}{}}}",
                    crate::active::events::event_field(h.event)
                ));
            }
            let key = format!("handler {}", id.0);
            if !census.drops(&key) {
                census.record(key, "script");
            }
        }
        if let Some(value) = presentation {
            attrs.push(crate::routes::split::modal_attrs(
                &value,
                &modal_key,
                props::has_prop(plan, id, PropId::AccessibilityRole),
            ));
        }
        let shell = !outlet.is_empty() && navigation_shell(plan, NodesId(id as u32));
        let window = (!shell && split_key.is_none())
            .then(|| crate::list_window::pitch(plan, node_id))
            .flatten();
        if let Some(window) = window {
            census.list_windows.include(window);
            if !props::has_prop(plan, id, PropId::AccessibilityRole) {
                attrs.push("role:'list'".into());
            }
        }
        let mut shell_children = None;
        let content = if let Some(row) = row_markup {
            row
        } else if let Some(markup) = crate::static_pages::live_node_markup(plan, id, census)? {
            format!("children:{}", markup.rows(id))
        } else if let Some(t) = text {
            crate::live_replies::content(plan, id, t)
        } else {
            let children = {
                let children = nested(
                    plan,
                    Some(NodesId(id as u32)),
                    node.arm,
                    census,
                    inner_scope,
                    split,
                )?;
                let children = crate::drawing::children(plan, &node, id, scope, census, children);
                let children = if tag == "select" {
                    format!(
                        "[{{tag:'option',key:'b{id}'+k,attrs:{{'data-control-blank':'',role:'none',hidden:'',disabled:''}},text:''}},...{children}]"
                    )
                } else {
                    children
                };
                let children = if tag == "select" || boundary {
                    crate::bindings::options(plan, id, scope, children, census)?
                } else {
                    children
                };
                let children = if shell {
                    shell_children = Some(children);
                    inert = ",inert:children.every(row=>row.inert===true)".into();
                    if crate::routes::joined(plan) {
                        attrs.push(crate::routes::pane_attr(
                            plan,
                            id,
                            "children.every(row=>row.inert===true)",
                        ));
                    }
                    if split {
                        let top = if crate::viewport_list::enabled(plan) {
                            crate::viewport_list::TOP
                        } else {
                            "row.attrs['data-route-top']===true"
                        };
                        attrs.push(format!("'data-route-top':children.some(row=>{top})"));
                    }
                    "children".into()
                } else {
                    children
                };
                let property = |prop: PropId| {
                    node.bindings
                        .iter()
                        .map(|b| plan.binding(b))
                        .find(|b| b.kind == BindingKind::Prop && b.id == prop as u16)
                        .map(|b| lower(plan, b.expr, scope))
                        .transpose()
                };
                match property(PropId::Virtualized)? {
                    Some(_) if window.is_some() => children,
                    Some(enabled) => {
                        let estimate =
                            property(PropId::EstimatedItemHeight)?.unwrap_or("32".into());
                        if crate::viewport_list::enabled(plan) {
                            format!(
                                "viewportStyleRows({children},({enabled})?'content-visibility:auto;contain-intrinsic-size:auto '+({estimate})+'px;flex-shrink:0;':'')"
                            )
                        } else {
                            format!(
                                "{children}.map(row=>({{...row,attrs:{{...row.attrs,style:(row.attrs.style||'')+(({enabled})?'content-visibility:auto;contain-intrinsic-size:auto '+({estimate})+'px;flex-shrink:0;':'')}}}}))"
                            )
                        }
                    }
                    None => {
                        if shell {
                            children
                        } else {
                            crate::bindings::hidden(
                                plan,
                                id,
                                scope,
                                if always_shown { "" } else { &inert },
                                split_key.is_some(),
                                children,
                                census,
                            )?
                        }
                    }
                }
            };
            if let Some(key) = &split_key {
                let media = split_width
                    .as_ref()
                    .map_or("&&routeSplitMedia.matches", |_| "");
                format!("...routeSplitView('s{id}'+k,{key}==={outlet}||splitActive{media},shown=>{children})")
            } else {
                format!("children:{children}")
            }
        };
        census.emitted_handlers += if node.handlers.len > 1 {
            handlers.len()
        } else {
            usize::from(press != "null")
        };
        let interaction = if let Some(action) = mounted_action {
            format!(",press:{press},action:{action},site:s,instance:k")
        } else if node.handlers.len > 1 {
            format!(",events:[{}]", handlers.join(","))
        } else if node.handlers.len == 0 && press == "null" {
            String::new()
        } else if scope.shared_press {
            format!(",press:{}", census.shared_press(id, &press))
        } else {
            format!(",press:{press}")
        };
        let event = node
            .handlers
            .iter()
            .next()
            .filter(|id| {
                node.handlers.len == 1 && !plan.facts.route_inputs.contains(&(id.0 as usize))
            })
            .map(|id| plan.handler(id).event)
            .filter(|kind| {
                crate::active::events::extended(*kind)
                    || (*kind == exact_plan::EventKind::Press
                        && ((node.node_type == NodeType::Control as u8
                            && matches!(tag, "input" | "select"))
                            || plan.facts.modules.admits_view(plan, &node)))
                    || (*kind == exact_plan::EventKind::Input
                        && !(census.development || transactional(plan)))
            })
            .map(crate::active::events::event_field)
            .unwrap_or_default();
        let fields = range_rows::fields(scope, id, shape.map(|(_, site)| site.level), &attrs);
        let split_row = split_key.as_ref().map_or("", |_| ",split:splitActive");
        let window = window
            .map(|window| window.row_fields(plan, scope))
            .transpose()?
            .unwrap_or_default();
        let focus = crate::focus::row(plan, id);
        let media = crate::media::row_field(plan, &node, inner_scope)?;
        let native_view = crate::modules::view_row_field(plan, &node, inner_scope)?;
        let row = format!(
            "{{tag:'{tag}'{}{},{fields},{content}{interaction}{event}{inert}{split_row}{scroll_frame}{choice}{pins}{pin}{window}{focus}{media}{native_view}}}",
            if namespace == crate::projection::nodes::SVG {
                format!(",ns:{}", quote(namespace))
            } else {
                String::new()
            },
            ["", ",control:1", ",control:2"][control as usize]
        );
        let row = props::artwork::wrap(plan, &node, row);
        let row = crate::routes::split::pane_row(row, split_key, split_width);
        let row = match shell_children {
            Some(children) if scope.flat => {
                let env = crate::shapes::environment(plan, scope);
                let mut params = vec!["children".to_owned(), "k".to_owned()];
                params.extend(env);
                let factory = census
                    .view_functions
                    .declare(&params.join(","), &format!("return {row}"));
                format!("{factory}({children},{})", params[1..].join(","))
            }
            Some(children) => format!("((children)=>({row}))({children})"),
            None => row,
        };
        let row = if crate::active::events::form(plan, &node) {
            format!("{{tag:'form',key:'f{id}'+k,attrs:{{novalidate:''}},children:[{row}]}}")
        } else {
            row
        };
        if let Some((shapes, site)) = shape {
            if let Some(row) = shapes.row(site, row) {
                rows.push((node.order, row));
            }
            continue;
        }
        let row = match row_plan {
            Some(rp) => crate::binding_elide::row_with(plan, id, scope, rp, row, census)?,
            None => row,
        };
        rows.push((node.order, row));
    }
    // A sparse selection visits only the route guards its own route can emit here.
    let candidates = census
        .shared_region_url
        .then(|| crate::regions::route_candidates(plan, parent, arm))
        .flatten();
    let regions: Box<dyn Iterator<Item = (usize, &exact_plan::RegionsRow)>> = match &candidates {
        Some(ids) => Box::new(ids.iter().map(|&id| (id, &plan.regions[id]))),
        None => Box::new(plan.regions_at(parent, arm)),
    };
    let lazy_window = scope
        .flat
        .then(|| crate::list_window::lazy_parent(plan, parent, !outlet.is_empty()))
        .flatten();
    for (id, region) in regions {
        #[cfg(test)]
        {
            let count = &plan.facts.publication_work.route_candidates;
            count.set(count.get() + 1);
        }
        let selected = plan.route_arm(id as u32);
        // A selected route's empty arms add no rows. Their guards are pure
        // route-name reads, so other routes add no code to this view.
        if (census.shared_region_url || plan.facts.tx_split || census.region_template)
            && selected.is_some_and(|index| {
                region
                    .arms
                    .iter()
                    .nth(index)
                    .is_none_or(|arm| plan.children(None, Some(arm)) == (&[][..], &[][..]))
            })
        {
            continue;
        }

        let baked_row = crate::markup::row::subject(census, id as u32);
        let reader = baked_row.is_some();
        let page = lazy_window
            .filter(|window| !reader && window.item_only_key)
            .and_then(|_| crate::derive::page_view(plan, region.subject));
        let subject = if let Some(subject) = baked_row {
            subject
        } else if let Some(ref view) = page {
            census.list_windows.page_items_indexed = Some(crate::expr::indexed(plan));
            view.clone()
        } else {
            match plan.baked_arms().get(&exact_plan::RegionsId(id as u32)) {
                Some(&branch) => {
                    let Some(arm) = region.arms.iter().nth(branch) else {
                        continue;
                    };
                    if plan.children(None, Some(arm)) == (&[][..], &[][..]) {
                        continue;
                    }
                    (branch == 0).to_string()
                }
                None => census.expression(plan, region.subject, scope, &format!("region:{id}")),
            }
        };
        // Each arm is one frame; a row binds its item (and its index, where the plan reads one), a match's first arm its value.
        let joined = scope.uses_route_frames(plan);
        let v = scope.next(joined);
        let indexed = joined && crate::expr::indexed(plan);
        let index = crate::expr::indexed(plan);
        let index = index.then(|| format!("x{}", v.trim_start_matches('v')));
        let key = |scope: &Scope| {
            if reader {
                Ok(format!("{v}[0]"))
            } else {
                key_expr(plan, region.key, scope)
            }
        };
        let (subject, row) = match &index {
            Some(x) if region.kind == RegionKind::Each && page.is_none() => {
                (format!("{subject}.map((v,i)=>[v,i])"), format!("[{v},{x}]"))
            }
            _ => (subject, v.clone()),
        };
        if scope.flat
            && (joined || range_rows::viewport_text(plan, id))
            && scope.qualified_keys
            && !split
            && !reader
            && !indexed
        {
            match range_rows::emit(plan, census, scope, id, &subject)? {
                Some(range_rows::Output::Children(value)) => return Ok(value),
                Some(range_rows::Output::Entry(value)) => {
                    rows.push((region.order, value));
                    continue;
                }
                None => {}
            }
        }
        let arms = region
            .arms
            .iter()
            .enumerate()
            .map(|(n, a)| {
                if !plan.baked_arm(a)
                    || crate::bindings::dead_length_arms(plan).contains(&a)
                    || selected.is_some_and(|selected| selected != n)
                {
                    let empty = (!census.literal_regions).then(|| "[]".to_owned());
                    return Ok((empty, scope.clone()));
                }
                if census.literal_regions && plan.children(None, Some(a)) == (&[][..], &[][..]) {
                    return Ok((None, scope.clone()));
                }
                let inner = match region.kind {
                    RegionKind::Each => scope.with(Some(v.clone()), index.clone(), false),
                    RegionKind::Match if n == 0 => {
                        scope.with(Some(v.clone()), None, subject.ends_with(".failure"))
                    }
                    _ => scope.with(None, None, false),
                }
                .in_region(id as u32);
                let body = nested(plan, None, Some(a), census, &inner, split)?;
                Ok((Some(body), inner))
            })
            .collect::<Checked<Vec<_>>>()?;
        if census.literal_regions && arms.iter().all(|(arm, _)| arm.is_none()) {
            continue;
        }
        let value = if scope.flat {
            view_arms::emit(
                plan,
                census,
                scope,
                id,
                region.kind,
                &subject,
                key,
                &v,
                index.as_deref(),
                &arms,
                lazy_window.filter(|_| region.kind == RegionKind::Each),
            )?
        } else {
            let arms = arms
                .into_iter()
                .map(|(body, _)| body.unwrap_or_else(|| "[]".into()))
                .collect::<Vec<_>>();
            let key = || key(&scope.with(Some(v.clone()), index.clone(), false));
            match (region.kind, arms.as_slice()) {
                (RegionKind::When, [a]) if indexed => format!(
                    "...({subject}?((items,indices)=>{a})([undefined,...items],[undefined,...indices]):[])"
                ),
                (RegionKind::When, [a]) if joined => {
                    format!("...({subject}?((items)=>{a})([undefined,...items]):[])")
                }
                (RegionKind::When, [a]) => format!("...({subject}?{a}:[])"),
                (RegionKind::When, [a, b]) if indexed => format!(
                    "...({subject}?((items,indices)=>{a})([undefined,...items],[undefined,...indices]):((items,indices)=>{b})([undefined,...items],[undefined,...indices]))"
                ),
                (RegionKind::When, [a, b]) if joined => format!(
                    "...({subject}?((items)=>{a})([undefined,...items]):((items)=>{b})([undefined,...items]))"
                ),
                (RegionKind::When, [a, b]) => format!("...({subject}?{a}:{b})"),
                (RegionKind::Each, [a]) if indexed && scope.qualified_keys => {
                    format!(
                        "...each({subject},([v,x])=>((items,indices)=>{})([v,...items],[x,...indices]),([v,x],key)=>((items,indices,parentKey)=>{{const k=JSON.stringify([...JSON.parse(parentKey||'[]'),[{id},key]]);return {a}}})([v,...items],[x,...indices],k))",
                        key()?
                    )
                }
                (RegionKind::Each, [a]) if indexed => format!(
                    "...each({subject},([v,x])=>((items,indices)=>{})([v,...items],[x,...indices]),([v,x],key)=>((items,indices)=>{{const k='r{id}:'+key;return {a}}})([v,...items],[x,...indices]))",
                    key()?
                ),
                (RegionKind::Each, [a]) if joined && scope.qualified_keys => format!(
                    "...each({subject},v=>((items)=>{})([v,...items]),(v,key)=>((items,parentKey)=>{{const k=JSON.stringify([...JSON.parse(parentKey||'[]'),[{id},key]]);return {a}}})([v,...items],k))",
                    key()?
                ),
                (RegionKind::Each, [a]) if joined => format!(
                    "...each({subject},v=>((items)=>{})([v,...items]),(v,key)=>((items)=>{{const k='r{id}:'+key;return {a}}})([v,...items]))",
                    key()?
                ),
                (RegionKind::Each, [a]) if scope.qualified_keys => {
                    format!(
                        "...each({subject},{}=>{},({row},key)=>((parentKey)=>{{const k=JSON.stringify([...JSON.parse(parentKey||'[]'),[{id},key]]);return {a}}})(k))",
                        if index.is_some() {
                            format!("({row})")
                        } else {
                            row.clone()
                        },
                        key()?
                    )
                }
                (RegionKind::Each, [a]) => format!(
                    "...each({subject},{}=>{},({row},key)=>{{const k='r{id}:'+key;return {a}}})",
                    if index.is_some() {
                        format!("({row})")
                    } else {
                        row.clone()
                    },
                    key()?
                ),
                (RegionKind::Match, [a, b]) if indexed => format!(
                    "...(({v})=>((items,indices)=>{v}===null?{b}:{a})([{v},...items],[undefined,...indices]))({subject})"
                ),
                (RegionKind::Match, [a, b]) => format!("...(({v})=>{v}===null?{b}:{a})({subject})"),
                _ => return Err("resource region beyond keyed each and option match".into()),
            }
        };
        if region.kind == RegionKind::Each
            && lazy_window.is_none()
            && !crate::viewport_list::retained(plan, id)
        {
            plan.facts.view_each.set(true);
        }
        rows.push((
            region.order,
            crate::viewport_list::region(plan, id, scope, value, census)?,
        ));
    }
    for (use_idx, u) in plan.uses_at(parent, arm) {
        let call = crate::component_factories::emit_use_call(
            plan,
            exact_plan::ComponentUsesId(use_idx as u32),
            scope,
            census,
            split,
            |plan, def_arm, census, def_scope, split| {
                nested(plan, None, Some(def_arm), census, def_scope, split)
            },
        )?;
        rows.push((u.order, call));
    }
    for (_, sl) in plan.slots_at(parent, arm) {
        rows.push((sl.order, "...($s?$s():[])".into()));
    }
    rows.sort_by_key(|r| r.0);
    let root = parent.is_none() && arm.is_none();
    let rows = rows.into_iter().map(|r| r.1).collect::<Vec<_>>().join(",");
    let mut initializers = Vec::new();
    if let Some(owner) = arm.filter(|_| parent.is_none()) {
        let dynamic = plan
            .slots
            .iter()
            .any(|s| s.owner == Some(owner) && sources::delayed(plan, s));
        let framed_owner = plan
            .component_def_frames
            .iter()
            .any(|df| df.slots.len > 0 && plan.component_def(df.def).arm == owner);
        if dynamic || scope.instances || framed_owner {
            for (i, id) in slots(plan).iter().enumerate() {
                let slot = &plan.slots[*id as usize];
                if slot.owner == Some(owner) {
                    initializers.push(if sources::delayed(plan, slot) {
                        let value = crate::list_maximum::admit(
                            plan,
                            slot.ty,
                            census.expression(plan, slot.init, scope, &format!("slot:{id}")),
                            plan.str(slot.name),
                        );
                        format!("routeLocal({i},k,()=>{value})")
                    } else {
                        format!("routeLocal({i},k)")
                    });
                }
            }
        }
    } else if root
        && plan
            .slots
            .iter()
            .any(|s| s.owner.is_none() && sources::delayed(plan, s))
    {
        initializers.push("initialize()".into());
    }
    if !initializers.is_empty() {
        return Ok(format!("({},[{rows}])", initializers.join(",")));
    }
    Ok(
        if lazy_window.is_some() && rows.starts_with("windowEach(") {
            rows
        } else {
            format!("[{rows}]")
        },
    )
}
pub(crate) fn slots<'a>(plan: &'a Plan) -> &'a [u32] {
    if let Some(cold) = &plan.facts.cold_region {
        &cold.slots
    } else {
        plan.facts.slots.get_or_init(|| active::reached(plan))
    }
}
pub(crate) const RUNTIME: &str = include_str!("resource.js");
pub(crate) use range_rows::each_runtime;

pub(crate) use sources::request_mount;

pub(crate) fn script(plan: &Plan, page: &mut Page, census: &mut Census) -> Checked<()> {
    if crate::routes::enabled(plan) || census.development && plan.router.is_some() {
        return crate::routes::script(plan, page, census);
    }
    if census.development || transactional(plan) {
        return crate::mutation::script(plan, page, census, census.development, None);
    }
    if plan.router.is_some() || !plan.mutations.is_empty() {
        return Err("resource routes or mutations".into());
    }
    let mut js = crate::expr::SCRIPT_START.to_owned();
    js.push_str("const r=document.currentScript.parentElement;");
    let extended = sources::extended(plan);
    let maximum_start = js.len();
    for (id, index) in slots(plan).iter().enumerate() {
        census.record(format!("slot {index}"), "script");
        let init = sources::initial(plan, *index, census);
        js.push_str(&format!("let s{id}={init};"));
    }
    if let Some(initializers) = sources::root_initializers(plan, census) {
        js.push_str(&initializers);
    }
    if extended {
        js.push_str(&sources::helpers(plan));
    }
    js.push_str("function scalar(v,t){if(typeof v!==t||(t==='number'&&!Number.isFinite(v)))throw Error('shape');return v}function array(v){if(!Array.isArray(v))throw Error('shape');return v}");
    if !extended && sources::has_record(plan) {
        js.push_str("function record(v,f){if(!v||typeof v!=='object'||Array.isArray(v))throw Error('shape');return f.map(([n,d])=>{if(!Object.hasOwn(v,n))throw Error('shape');return d(v[n])})}");
    }
    js.push_str("const resources=[");
    for (id, r) in plan.resources.iter().enumerate() {
        let initial = sources::resource(plan, r)?;
        let fetch = plan
            .fetches
            .iter()
            .find(|f| plan.str(plan.sources[f.source.0 as usize].name) == plan.str(r.source))
            .ok_or("resource needs a declared source")?;
        let request = if sources::carried(plan, fetch) || !plan.str(fetch.body).is_empty() {
            if fetch.params.len != r.args.len {
                return Err("resource source argument count".into());
            }
            let args = sources::arguments(plan, r)?;
            format!("({})([{args}])", sources::request(plan, fetch)?)
        } else {
            let mut url = plan.str(fetch.url).to_string();
            if fetch.params.len != r.args.len {
                return Err("resource source argument count".into());
            }
            for (part, arg) in fetch.params.iter().zip(r.args.iter()) {
                let arg = crate::lowering::lower(plan, plan.arg(arg).expr)?;
                let crate::lowering::Expr::Text(value) = arg.value else {
                    return Err("resource request needs constant string arguments".into());
                };
                let encoded = value.bytes().fold(String::new(), |mut out, b| {
                    use std::fmt::Write;
                    if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                        out.push(b as char);
                    } else {
                        write!(out, "%{b:02X}").unwrap();
                    }
                    out
                });
                url = url.replace(
                    &format!("{{{}}}", plan.str(plan.fetch_parts[part.0 as usize].name)),
                    &encoded,
                );
            }
            format!(
                "({{method:{},url:{},body:'',headers:[]}})",
                quote(plan.str(fetch.method)),
                quote(&url)
            )
        };
        let gate = r
            .gate
            .iter()
            .map(|a| expr(plan, plan.arg(a).expr))
            .collect::<Checked<Vec<_>>>()?;
        // An absent gate state is unevaluated; false is the engine's sleeping state.
        let source = if extended {
            format!("source:{},", quote(plan.str(r.source)))
        } else {
            String::new()
        };
        js.push_str(&format!("{{{source}value:{initial},pending:false,failed:false,failure:null,gate:{},decode:v=>{},request:()=>{request}}},",crate::mutation::resource_gate(&gate,&initial),decode(plan,r.ty,&sources::selected(plan,fetch.pointer,"v"),extended.then(|| plan.str(r.name)))?));
        let key = format!("resource {id}");
        if !census.drops(&key) {
            census.record(key, "script");
        }
    }
    let guarded = guarded(plan, None) || crate::expr::dataset::guarded_dataset_resources(plan);
    // A resource gate that can feed itself settles inside a turn, as arithmetic does.
    let turned = guarded || crate::mutation::can_cycle_gates(plan);
    js.push_str(if turned {
        "];const k='';const view=()=>"
    } else {
        "];const k='';function render(){patch(r,"
    });
    let view_body = children(plan, None, None, census)?;
    census.emitted_component_defs.clear();
    let view_fns = census.view_functions.take();
    js.push_str(&view_body);
    js.push_str(if turned { ";" } else { ")} " });
    js.push_str(&view_fns);
    let template =
        crate::routes::select_template(RUNTIME, "reask", turned || sources::can_reask(plan));
    let template = request_mount(&template, plan)?;
    let runtime = crate::bindings::data_resource_patch(plan, &template)?;
    let template = crate::head::simple_patch(plan, &runtime, census)?;
    let mut runtime =
        crate::mutation::guard_gates(plan, each_runtime(plan, &template, false)?, false)?;
    if extended {
        runtime = runtime
            .replace(
                "catch{kind='Shape'}",
                "catch(error){kind='Shape';reply.message=error.message}",
            )
            .replace(
                "reply.message||'',",
                "reply.message?resource.source+': '+reply.message:'',",
            );
    }
    if turned {
        runtime = crate::expr::dataset::guard_resource_turn(plan, &mut js, runtime, guarded)?;
    }
    js.push_str(&page.cold.activation());
    let runtime = runtime.replace(
        "node.onclick=row.press||null;",
        &(page.cold.bind_action(plan, false) + "node.onclick=row.press||null;"),
    );
    let runtime = crate::number_rows::wire(plan, runtime, false)?;
    let runtime = crate::active::events::wire(plan, &runtime, "node.onclick=row.press||null;")?;
    let runtime = runtime.as_str();
    if plan
        .nodes
        .iter()
        .any(|n| !n.handlers.is_empty() && crate::admission::repeated(plan, n.parent, n.arm))
    {
        js.push_str(&runtime.replace(
            "node.onclick=row.press||null;",
            "node._press=row.press;node._door=e=>r.contains(node)?(node._press(e),'Accepted'):'Dropped';node.onclick=row.press?node._door:null;",
        ));
    } else {
        js.push_str(runtime);
    }
    if page.cold.actions() {
        js.push_str(if turned {
            "drain(verdict!=='Accepted');"
        } else {
            "drain();"
        });
    }
    js.push_str("})();</script>");
    census.handler_count(plan, census.emitted_handlers)?;
    js.insert_str(
        maximum_start,
        &crate::list_maximum::runtime(plan, false, crate::list_maximum::Carrier::Resource),
    );
    page.activation = crate::expr::script(plan, js, false, false, census)?;
    Ok(())
}

#[cfg(test)]
#[path = "resource_tests.rs"]
mod resource_tests;
