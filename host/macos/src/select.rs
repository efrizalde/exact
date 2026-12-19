//! Plan-level capability selection for macOS Core products (`LLP 1252`, `LLP 1258.001`, `P9`).

use crate::MacosAppConfig;
use exact_apple_tool::{
    build::{scene_catalogue, CapturedInputs, CoreArchivePlan},
    selection,
};
use exact_plan::{EventKind, NodesRow, Opcode, Plan};
use exact_schema::{NodeType, PropId, StyleId};

// The flags used to generate Swift links and the template's capability set
// come from one declaration. Destructure Core exhaustively so new archive
// inputs require a compatibility decision.
macro_rules! selection_flags {
    (core { $($core:ident: $linked:literal,)* } swift { $($flag:ident: $enabled:literal,)* }) => {
        /// Resolved single-archive build selection for a macOS Core product (`P11`).
        #[derive(Clone, Debug)]
        pub struct SelectedPlan {
            pub archive_plan: CoreArchivePlan,
            pub worker_font_weights: Vec<u32>,
            pub image_events: exact_apple_tool::build::ImageEvents,
            pub reader_loads: Vec<usize>,
            pub reader_messages: Vec<usize>,
            pub reader_closes: Vec<usize>,
            pub launch: Vec<String>,
            pub(crate) world_selector: String,
            pub captured: Option<CapturedInputs>,
            $(pub $flag: bool,)*
            pub no_std: bool,
        }

        /// Full-capability selection for the cached dynamic-core `ExactDevHost.app` template.
        pub(crate) fn dynamic_dev_selection(minimum_os: &str) -> SelectedPlan {
            SelectedPlan {
                $($flag: $enabled,)*
                no_std: false,
                archive_plan: CoreArchivePlan {
                    $($core: $linked,)*
                    target: macos_target_triple().to_owned(),
                    deployment_target: Some(minimum_os.to_owned()),
                    catalogue: "rust-vectors-admission-images".to_owned(),
                    piece: "inputs".to_owned(),
                    mac_store: None,
                    mac_store_package: None,
                    mac_store_sources: Vec::new(),
                },
                worker_font_weights: Vec::new(),
                image_events: exact_apple_tool::build::ImageEvents {
                    load: true,
                    error: true,
                },
                reader_loads: Vec::new(),
                reader_messages: Vec::new(),
                reader_closes: Vec::new(),
                launch: Vec::new(),
                world_selector: String::new(),
                captured: Some(CapturedInputs {
                    clock: true,
                    shown: true,
                }),
            }
        }


        impl SelectedPlan {
            pub(crate) fn capabilities(&self) -> std::collections::BTreeSet<&'static str> {
                let CoreArchivePlan {
                    target: _, deployment_target: _, catalogue: _, piece: _,
                    mac_store, mac_store_package, mac_store_sources, $($core,)*
                } = &self.archive_plan;
                let mut flags = std::collections::BTreeSet::new();
                let mut add = |name, enabled: bool| flags.extend(enabled.then_some(name));
                $(add(stringify!($flag), self.$flag);)*
                $(add(concat!("core.", stringify!($core)), *$core);)*
                add("image_load", self.image_events.load);
                add("image_error", self.image_events.error);
                add("captured_clock", self.captured.is_some_and(|c| c.clock));
                add("captured_shown", self.captured.is_some_and(|c| c.shown));
                add("store", mac_store.is_some() || mac_store_package.is_some() || !mac_store_sources.is_empty());
                add("launch", !self.launch.is_empty());
                add("reader", !self.reader_loads.is_empty() || !self.reader_messages.is_empty() || !self.reader_closes.is_empty());
                flags
            }
        }
    };
}

selection_flags! {
    core {
        development: true,
        images: true,
        worlds: false,
        tier2: false,
        gestures: false,
        tier2_stress_lab: false,
        literal_colours: true,
        debug_info: false,
        appkit_host: true,
        mac_reader: false,
        mac_markdown: true,
        host_requires_std: true,
        ibex_carrier: false,
        app_modules: false,
        app_module_views: false,
        worker_haptics: false,
        wakelock: false,
        orientationlock: false,
        audio: false,
        clipboard_writer: false,
        bar_menus: false,
        arrangement: false,
        key_routes: false,
        file_picker: false,
        bound_path: true,
        date_picker: true,
        select_control: false,
        switch_control: false,
        wall_clock: true,
        button_metrics: false,
        root_settings: false,
    }
    swift {
        worker_engine: false,
        typography: true,
        custom_fonts: true,
        font_families: true,
        native_hints: true,
        scene_admission: true,
        caret_color: true,
        appearance: true,
        visual_effects: true,
        snap: true,
        scroll_indicators: true,
        scroll_policy: true,
        scroll_positions: true,
        scroll_geometry: true,
        scroll: true,
        virtual_lists: true,
        pinned_headers: true,
        grouped_rows: true,
        viewport: true,
        system_scheme: true,
        window_content_insets: true,
        screen_insets: true,
        native_chain: true,
        opening_cover: false,
        window_page: true,
        window_name: true,
        keep_running: true,
        accessory: true,
        image_edges: true,
        symbol_paint: true,
        field: true,
        recipient_fields: true,
        markdown_editor: true,
        textarea: true,
        growing_textarea: true,
        form_controls: true,
        tab_strips: true,
        radio_strips: true,
        choice_states: true,
        vectors: true,
        vector_metrics: true,
        transport: true,
        clock: true,
        frame_timers: true,
        heading: true,
        test_identifiers: true,
        router: true,
        route_sheets: true,
        route_inspectors: false,
        menus: true,
        dock: true,
        status_items: true,
        tooltips: true,
        tab_indices: true,
        return_presses: true,
        retain_focus: true,
        dialogs: true,
        dialog_commands: true,
        toggle_events: true,
        shortcuts: true,
        opening_keys: false,
        ordered_keys: false,
        prepare_editor: false,
        select_text: true,
        field_selection: true,
        document_selection: true,
        range_frame: true,
        replace_text: true,
        context_menus: true,
        multi_window: true,
        host_commands: true,
        share: true,
        open_url: true,
        reveal: true,
        window_commands: true,
        page_zoom: true,
        nav_chrome: true,
        navigation_scroll: true,
        header_search: true,
        hrefs: true,
        drag_links: true,
        local_drops: true,
        spring_links: true,
        material: true,
        box_shadow: true,
        gradient: true,
        text_selection: true,
        inline_paragraphs: true,
        transform: true,
        fades: true,
        transitions: true,
        layout_transitions: true,
        hover: true,
        pointer: true,
        mouse_press: true,
        field_keys: true,
        editor_keys: true,
        key_capture: true,
        focus_ring_override: true,
        video: true,
        video_controls: false,
        webview: false,
        prewarm_reader: false,
        native_views: false,
        worlds: false,
        origin: false,
        workspace: true,
        styled_measure: true,
        tier2: false,
    }
}

impl SelectedPlan {
    pub(crate) fn session_prefix(&self) -> &'static str {
        if self.worker_engine {
            "exact_worker_"
        } else {
            self.captured.map_or("exact_session_", |c| c.prefix())
        }
    }

    pub(crate) fn collects_menu_rows(&self) -> bool {
        self.native_hints && (self.context_menus || (self.status_items && self.dialogs))
    }

    pub(crate) fn worker_needs_faces(&self) -> bool {
        self.font_families
            || self.worker_font_weights.is_empty()
            || self.worker_font_weights.iter().any(|w| w % 100 != 0)
    }

    pub fn segmented_controls(&self) -> bool {
        self.tab_strips || self.radio_strips
    }
}

/// Target triple for native Apple Silicon / Intel macOS builds.
pub fn macos_target_triple() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "x86_64-apple-darwin"
    } else {
        "aarch64-apple-darwin"
    }
}

/// Swift target triple for `xcrun --sdk macosx swiftc`.
pub fn swift_target_triple(minimum_os: &str) -> String {
    let arch = if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else {
        "arm64"
    };
    format!("{arch}-apple-macos{minimum_os}")
}

// An empty set requests the full range for computed weights. For literals
// include body and heading defaults, and bound the amount of work at launch.
fn worker_font_weights(plan: &Plan) -> Vec<u32> {
    let mut weights = std::collections::BTreeSet::from([400, 700]);
    for b in plan.bindings.iter().filter(|b| {
        b.kind == exact_plan::BindingKind::Style && b.id == exact_schema::StyleId::FontWeight as u16
    }) {
        let Some(choices) = exact_core_plan::literal_numbers(plan, &b) else {
            return Vec::new();
        };
        weights.extend(choices.into_iter().map(|n| (n as u32).clamp(100, 900)));
        if weights.len() > 9 {
            return Vec::new();
        }
    }
    weights.into_iter().collect()
}

fn plan_uses_form_controls(plan: &Plan) -> bool {
    plan.nodes.iter().any(|n| {
        if n.node_type != NodeType::Control as u8 {
            return false;
        }
        let ty = exact_apple_tool::admit::last_prop(plan, &n, PropId::Type)
            .and_then(|b| selection::literal_string(plan, b.expr));
        !matches!(ty, Some("button" | "progress"))
    })
}

// The scene carries the role and selection, but no per-node appearance override.
// A custom face excludes only its own family, so custom radios can coexist with plain tabs.
fn plan_uses_segments(plan: &Plan, group: &str, item: &str, state: PropId) -> bool {
    use exact_plan::BindingKind;
    if !selection::native_property(plan, &[state]) {
        return false;
    }
    let mut has_group = false;
    for node in plan.nodes.iter() {
        for role in node
            .bindings
            .iter()
            .map(|id| plan.binding(id))
            .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::AccessibilityRole as u16)
        {
            let name = selection::literal_string(plan, role.expr);
            if name.is_none_or(|role| role == group || role == item) {
                if node.bindings.iter().any(|id| {
                    let b = plan.binding(id);
                    b.kind == BindingKind::Style
                        && b.id == exact_schema::StyleId::Appearance as u16
                        && selection::literal_string(plan, b.expr) != Some("auto")
                }) {
                    return false;
                }
                has_group |= name != Some(item);
            }
        }
    }
    has_group
}

// Only internal links send Navigate to Core. A computed href or target can
// start opening windows after launch, so only rule out known literals here.
fn plan_uses_window_links(plan: &Plan) -> bool {
    plan.nodes.iter().any(|node| {
        let mut internal = false;
        let mut target = None;
        let mut settings = false;
        for binding in node.bindings.iter().map(|id| plan.binding(id)) {
            if binding.kind != exact_plan::BindingKind::Prop {
                continue;
            }
            if binding.id == PropId::Href as u16 {
                internal = selection::literal_string(plan, binding.expr)
                    .is_none_or(|url| url.starts_with('/') && !url.starts_with("//"));
            } else if binding.id == PropId::Target as u16 {
                target = Some(
                    selection::literal_string(plan, binding.expr).is_none_or(|value| {
                        value.eq_ignore_ascii_case("_blank")
                            || value.starts_with("_exact_")
                            || exact_core_plan::native_tables::appkit_window_name(value)
                    }),
                );
            } else if binding.id == PropId::AccessibilityKeyShortcuts as u16 {
                settings = selection::literal_string(plan, binding.expr)
                    .is_none_or(exact_core_plan::native_tables::appkit_settings_shortcut);
            }
        }
        internal && target.unwrap_or(settings)
    })
}

fn plan_uses_menu_placement(plan: &Plan, token: &str) -> bool {
    plan.bindings.iter().any(|binding| {
        if binding.kind != exact_plan::BindingKind::Prop
            || binding.id != PropId::MenuPlacement as u16
        {
            return false;
        }
        let Some(value) = selection::literal_string(plan, binding.expr) else {
            return true;
        };
        // A custom title can itself contain a placement token.
        let (before, after) = match value.split_once("menu(") {
            Some((head, title)) => (head, title.split_once(')').map_or("", |(_, tail)| tail)),
            None => (value, ""),
        };
        before
            .split_whitespace()
            .chain(after.split_whitespace())
            .any(|id| id == token)
    })
}

fn uses_shared_editor(plan: &Plan) -> bool {
    plan.nodes.iter().any(|node| {
        node.node_type == NodeType::TextInput as u8
            && !node.bindings.iter().any(|id| {
                let b = plan.binding(id);
                let literal = || selection::literal_string(plan, b.expr);
                b.kind == exact_plan::BindingKind::Prop
                    && match PropId::from_wire(b.id) {
                        Some(PropId::SemanticTag) => literal() == Some("textarea"),
                        Some(PropId::Type) => literal() == Some("password"),
                        Some(PropId::Multiple) => true,
                        _ => false,
                    }
            })
    })
}

pub(crate) fn handles_event(plan: &Plan, node: &NodesRow, event: EventKind) -> bool {
    node.handlers
        .iter()
        .any(|id| plan.handler(id).event == event)
}

// An action prop can forward an event through several component uses.
// Only the shortest bound prefix for each action can expose a trailing parameter.
fn takes_event_record(plan: &Plan, event: EventKind, values: u32) -> bool {
    let mut pending: Vec<_> = plan
        .handlers
        .iter()
        .filter(|h| h.event == event)
        .map(|h| (h.action, h.args.len + values))
        .collect();
    let mut seen = std::collections::BTreeMap::new();
    while let Some((action, bound)) = pending.pop() {
        if seen.get(&action.0).is_some_and(|&prior| prior <= bound) {
            continue;
        }
        seen.insert(action.0, bound);
        if let Some((def, slot)) = plan.component_action_prop(action) {
            for frame in plan.component_use_frames.iter() {
                if plan.component_use(frame.use_id).def == def {
                    if let Some(id) = frame.action_args.iter().nth(slot as usize) {
                        let arg = plan.component_use_action(id);
                        pending.push((arg.target, bound.saturating_add(arg.curried.len)));
                    }
                }
            }
        } else if plan.action(action).params.len > bound {
            return true;
        }
    }
    false
}

/// Select the single staticlib archive, scene catalogue, and Swift feature flags for `plan`.
pub fn select_for_plan(plan: &Plan, config: &MacosAppConfig, release: bool) -> SelectedPlan {
    use exact_apple_tool::build::native_views::local;
    select_with_modules(
        plan,
        config,
        release,
        local::has_views(plan),
        local::has_calls(plan),
    )
}

pub(crate) fn uses_page_zoom(plan: &Plan) -> bool {
    exact_core_plan::any_command(plan, |name, _| name == exact_core_plan::PAGE_ZOOM_COMMAND)
}

pub(crate) fn select_with_modules(
    plan: &Plan,
    config: &MacosAppConfig,
    release: bool,
    local_views: bool,
    app_modules: bool,
) -> SelectedPlan {
    let vectors = selection::native(plan, "Svg");
    let images = selection::native(plan, "Image") || vectors;
    let custom_fonts = exact_core_link::plan_uses_custom_fonts(plan);
    let typography =
        selection::typography(plan) || exact_core_link::plan_uses_font_typography(plan);
    let reveal = exact_core_link::plan_uses_element_scroll(plan);
    let share = exact_core_plan::any_command(plan, |name, _| name == "share");
    let open_url = exact_core_plan::any_command(plan, |name, n| name == "openURL" && n == 1);
    let host_commands =
        exact_core_link::plan_uses_host_commands(plan) || reveal || share || open_url;
    let multi_window = exact_core_link::plan_uses_open_window(plan)
        || !plan.route_windows.is_empty()
        || plan_uses_window_links(plan);
    let scene_admission = selection::native(plan, "Head")
        || selection::landmarks(plan)
        || selection::colour_scopes(plan)
        || exact_core_link::plan_uses_set_scheme(plan);
    let appearance = selection::appearance(plan);
    let visual_effects = selection::visual_effects(plan);
    let snap = selection::snap(plan);
    let dialog_commands = exact_core_link::dialog_commands_required(plan);
    let has_prop = |prop| selection::native_property(plan, &[prop]);
    let context_popover = has_prop(PropId::ContextPopover);
    use exact_plan::EventKind::*;
    let handles =
        |events: &[exact_plan::EventKind]| plan.handlers.iter().any(|h| events.contains(&h.event));
    let toggle_events = handles(&[Toggle]);
    let context_menus = context_popover || handles(&[Contextmenu]);
    let tooltips = has_prop(PropId::Title);
    let tab_indices = has_prop(PropId::TabIndex);
    let return_presses = has_prop(PropId::ReturnPresses);
    let retain_focus = has_prop(PropId::RetainFocus);
    let shortcuts = has_prop(PropId::AccessibilityKeyShortcuts);
    let menus = shortcuts
        || has_prop(PropId::MenuPlacement)
        || has_prop(PropId::MenuRemove)
        || has_prop(PropId::MenuKeys);
    let dialogs = selection::alerts(plan) || dialog_commands || toggle_events || context_popover;
    let form_controls = plan_uses_form_controls(plan);
    let nav_chrome = selection::navigation_chrome(plan);
    let hrefs = selection::hrefs(plan);
    let material = exact_core_link::plan_uses_material(plan);
    let box_shadow = exact_core_link::plan_uses_box_shadow(plan);
    let fades = exact_core_link::plan_uses_animations(plan);
    let uses_timing = |id: exact_schema::StyleId| {
        plan.bindings.iter().any(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == id as u16
                && !exact_core_plan::literal_value(plan, &b)
                    .is_some_and(|v| v.as_str().is_some_and(|s| s.trim() == "none"))
        })
    };
    let layout_transitions = uses_timing(exact_schema::StyleId::LayoutTransition);
    let transitions = layout_transitions || uses_timing(exact_schema::StyleId::Transition);
    let transform = transitions || exact_core_link::plan_uses_translate(plan)
        || plan.bindings.iter().any(|b| {
            exact_core_plan::presentation::planar_rotation(plan, &b).map_or_else(
                || exact_core_plan::presentation::rotates(&b) && exact_core_plan::literal_value(plan, &b).is_none(),
                |angle| angle % 360. != 0.,
            )
                || (b.kind == exact_plan::BindingKind::Style
                    && b.id == exact_schema::StyleId::Scale as u16
                    && !matches!(exact_core_plan::literal_value(plan, &b), Some(exact_plan::Value::Number(n)) if n as f32 == 1.0))
        });
    let native_views = local_views || exact_core_link::plan_uses_native_views(plan);
    let webview = crate::reader::selected(plan);
    let reader_loads = crate::reader::listeners(plan, exact_plan::EventKind::Load);
    let video = exact_core_link::plan_uses_video(plan);
    let page_zoom = uses_page_zoom(plan);
    let video_controls = video && exact_core_link::plan_uses_video_controls(plan);
    let (window_content_insets, screen_insets) = selection::appkit_window_insets(plan);
    let system_scheme = selection::reads_resource(plan, "exactViewport", &["prefersColorScheme"]);
    let viewport = page_zoom
        || system_scheme
        || window_content_insets
        || screen_insets
        || selection::appkit_viewport(plan);
    let mouse_press = plan.takes_mouse_record();
    let has_style = |id: StyleId| {
        plan.bindings
            .iter()
            .any(|b| b.kind == exact_plan::BindingKind::Style && b.id == id as u16)
    };
    let pointer =
        handles(&[Pan, Pointerdown, Pointermove, Pointerup]) || has_style(StyleId::Cursor);
    let hover = handles(&[Hover]);
    let key_capture = handles(&[Keycapture]);
    let field_keys = key_capture || handles(&[Key, Focus, Blur, Focusin, Focusout]);
    let node_has = |kind: NodeType, prop| {
        plan.nodes.iter().any(|n| {
            n.node_type == kind as u8
                && n.bindings.iter().any(|id| {
                    let b = plan.binding(id);
                    b.kind == exact_plan::BindingKind::Prop
                        && PropId::from_wire(b.id) == Some(prop)
                        && (prop != PropId::Markup
                            || selection::literal_string(plan, b.expr) != Some("none"))
                        && (prop != PropId::Multiple
                            || plan.read_code(plan.code(b.expr)).0
                                != [Opcode::Bool as u8, 0, Opcode::Return as u8])
                })
        })
    };
    let text_input_has = |prop| node_has(NodeType::TextInput, prop);
    let markdown_reader = node_has(NodeType::Text, PropId::Markup);
    let markdown_editor = text_input_has(PropId::Markup);
    let focus_ring_override = config.store || exact_core_plan::uses_focus_ring_override(plan);
    let growing_textarea = selection::growing_textarea(plan);
    let image_events = exact_apple_tool::build::ImageEvents::select(plan, images, false);
    let pointer_or_field_keys = hover || pointer || mouse_press || field_keys;
    let range_frame = exact_core_plan::uses_range_frame(plan);
    let field = selection::native(plan, "Field");
    let text_selection = exact_core_plan::uses_text_selection(plan);
    let listeners = |event| {
        plan.nodes
            .iter()
            .filter(move |node| handles_event(plan, node, event))
    };
    let listens = |kind: NodeType, event| listeners(event).any(|node| node.node_type == kind as u8);
    let replace_text =
        field && exact_core_plan::any_command(plan, |name, _| name == "setRangeText");
    let field_selection = field
        && (range_frame
            || exact_core_plan::any_command(plan, |name, _| name == "setSelectionRange")
            || listens(NodeType::TextInput, Selectionchange)
            || (replace_text && takes_event_record(plan, Input, 1)));
    let document_selection = text_selection
        && (range_frame
            || exact_core_plan::any_command(plan, |name, _| name == "removeAllRanges")
            || listens(NodeType::Text, Selectionchange));
    let selection_input = field_selection || document_selection;
    // These inputs need both native hints and captured input.
    let shown_input = selection_input || native_views || dialogs || form_controls || context_menus;
    let scroll_policy =
        selection::native_property(plan, &exact_schema::safe_area::SCROLL_PROPERTIES);
    let scroll_geometry = selection::geometry_scroll(plan);
    let native_hints = shown_input
        || !plan.route_inspectors.is_empty()
        || scroll_geometry
        || scroll_policy
        || image_events.any()
        || growing_textarea
        || focus_ring_override
        || markdown_reader
        || markdown_editor
        || selection::native_hints(plan)
        || text_input_has(PropId::Type)
        || menus
        || tooltips
        || tab_indices
        || return_presses
        || retain_focus
        || scene_admission
        || shortcuts
        || host_commands
        || visual_effects
        || snap
        || nav_chrome
        || hrefs
        || material
        || box_shadow
        || fades
        || transform
        || webview
        || video
        || viewport
        || pointer_or_field_keys;
    let scroll = selection::native(plan, "Scroll");
    let textarea = selection::textarea(plan);
    let tier2 = selection::needs_tier2_text(plan);
    let test_identifiers = selection::test_identifiers(plan);
    let router = plan.router.is_some();
    let clock = selection::clock(plan);
    let captured = CapturedInputs::for_plan(
        plan,
        clock || dialog_commands,
        scroll,
        false,
        shown_input || pointer_or_field_keys || hrefs,
    );
    let transport = !plan.fetches.is_empty();
    let piece = match captured {
        Some(c) if c.clock || scroll || pointer_or_field_keys || dialog_commands => "inputs",
        Some(_) => "shown",
        None if transport => "transport",
        None => "session",
    };
    let catalogue = scene_catalogue(vectors, scene_admission, native_hints, typography, images);
    let development = !release;
    let ibex_carrier = (!config.store || !config.store_sources.is_empty())
        && exact_core_plan::has_app_sources(plan);
    let bound_path = vectors
        && (0..plan.nodes.len() as u32).any(|i| exact_vector::lower::has_bound_path(plan, i));
    let mut archive_plan = CoreArchivePlan {
        target: macos_target_triple().to_owned(),
        deployment_target: Some(config.minimum_os.clone()),
        development,
        catalogue,
        piece: piece.to_owned(),
        images,
        worlds: false,
        tier2,
        gestures: false,
        tier2_stress_lab: false,
        literal_colours: true,
        debug_info: release,
        appkit_host: true,
        mac_reader: false,
        mac_markdown: markdown_reader,
        host_requires_std: selection_input
            || webview
            || markdown_reader
            || markdown_editor
            || custom_fonts
            || multi_window
            || host_commands
            || test_identifiers,
        ibex_carrier,
        app_modules,
        app_module_views: local_views,
        worker_haptics: false,
        wakelock: exact_core_plan::wakelock_required(plan),
        orientationlock: false,
        audio: false,
        clipboard_writer: exact_core_plan::clipboard_writer_required(plan),
        bar_menus: false,
        arrangement: false,
        key_routes: false,
        file_picker: false,
        bound_path,
        date_picker: selection::date_picker(plan, false, false),
        select_control: false,
        switch_control: false,
        wall_clock: selection::reads_wall_clock(plan),
        button_metrics: false,
        root_settings: plan.root_settings_required(),
        mac_store: config.store.then(|| "store.rs".into()),
        mac_store_package: None,
        mac_store_sources: if config.store && config.store_sources.is_empty() {
            exact_core_plan::app_sources(plan)
        } else {
            config.store_sources.clone()
        },
    };
    let no_std = archive_plan.uses_no_std();
    // Every selected entry must accept a WorkerSession. Companions with
    // direct engine access stay on the ordinary captured session.
    let virtual_lists = scroll && exact_core_plan::lists::uses_window(plan);
    let worker_engine = config.worker_engine
        && release
        && scroll
        && !no_std
        && (virtual_lists || config.workspace.is_some());
    let mut key_listeners = listeners(Key);
    let first = key_listeners.next();
    let keyboard = key_capture || shortcuts || first.is_some();
    let editor_keys = field && key_capture || listens(NodeType::TextInput, Key);
    let select_text =
        host_commands && exact_core_plan::any_command(plan, |name, _| name == "selectText");
    let can_focus = select_text
        || replace_text
        || selection::autofocus(plan)
        || (host_commands
            && exact_core_plan::any_command(plan, |name, argc| name == "focus" && argc != 0));
    let keyboard_focus = keyboard && can_focus;
    let prepare_editor = keyboard_focus && field && uses_shared_editor(plan);
    // A handler can remove its editor or change the first eligible listener
    // without issuing a focus command. Even one template can have many instances.
    let ordered_keys = worker_engine
        && keyboard
        && (can_focus
            || editor_keys
            || (shortcuts && (field || first.is_some()))
            || key_listeners.next().is_some()
            || first.is_some_and(|node| {
                std::iter::successors(Some(node), |n| n.parent.map(|id| plan.node(id)))
                    .any(|n| n.arm.is_some())
            })
            || (host_commands
                && exact_core_plan::any_command(plan, |name, _| {
                    matches!(name, "focus" | "blur" | "setRangeText")
                })));
    archive_plan.mac_reader = worker_engine && webview;
    SelectedPlan {
        worker_engine,
        archive_plan,
        typography,
        custom_fonts,
        worker_font_weights: worker_font_weights(plan),
        font_families: custom_fonts || markdown_reader || has_style(StyleId::FontFamily),
        native_hints,
        scene_admission,
        caret_color: field && has_style(StyleId::CaretColor),
        appearance,
        visual_effects,
        snap,
        scroll_indicators: selection::scroll_indicators(plan),
        scroll_policy,
        scroll_positions: selection::native_property(
            plan,
            &[PropId::ScrollLeft, PropId::ScrollTop],
        ),
        scroll_geometry,
        pinned_headers: scroll && selection::pinned_headers(plan),
        grouped_rows: plan
            .bindings
            .iter()
            .any(|b| exact_core_plan::presentation::grouped_row(&b)),
        scroll,
        virtual_lists,
        viewport,
        system_scheme,
        window_content_insets,
        screen_insets,
        native_chain: selection::native_chain(plan),
        opening_cover: worker_engine
            && viewport
            && exact_core_plan::native_tables::opening_viewport_cover(plan),
        keep_running: config.window.keep_running,
        accessory: config.accessory,
        window_name: selection::reads_resource(plan, exact_plan::page::SOURCE, &["name"]),
        window_page: plan
            .resources
            .iter()
            .any(|row| exact_core_plan::host_facts::reads_window(plan, row, None)),
        symbol_paint: has_style(StyleId::SymbolRendering),
        image_events,
        image_edges: has_prop(PropId::SafeAreaExtend),
        field,
        recipient_fields: text_input_has(PropId::Multiple),
        markdown_editor,
        textarea,
        growing_textarea,
        form_controls,
        tab_strips: plan_uses_segments(plan, "tablist", "tab", PropId::AccessibilitySelected),
        radio_strips: plan_uses_segments(plan, "radiogroup", "radio", PropId::AccessibilityChecked),
        choice_states: selection::native_property(
            plan,
            &[
                PropId::AccessibilityChecked,
                PropId::AccessibilityPressed,
                PropId::AccessibilitySelected,
            ],
        ),
        vectors,
        vector_metrics: vectors
            && plan.bindings.iter().any(|b| {
                b.kind == exact_plan::BindingKind::Style
                    && matches!(
                        StyleId::from_bit(b.id.into()),
                        Some(StyleId::R | StyleId::StrokeWidth | StyleId::StrokeOpacity)
                    )
                    && exact_core_plan::literal_value(plan, &b).is_none()
            }),
        transport,
        clock,
        frame_timers: plan.timers.iter().any(|t| t.frame),
        heading: selection::heading(plan),
        test_identifiers,
        router,
        route_inspectors: !plan.route_inspectors.is_empty(),
        route_sheets: router
            && plan.routes.iter().any(|row| {
                matches!(
                    row.presentation,
                    exact_plan::RoutePresentation::Sheet
                        | exact_plan::RoutePresentation::ModalOnCompact
                )
            }),
        menus,
        dock: menus && plan_uses_menu_placement(plan, "dock"),
        status_items: menus && plan_uses_menu_placement(plan, "status"),
        tooltips,
        tab_indices,
        return_presses,
        retain_focus,
        dialogs,
        dialog_commands,
        toggle_events,
        shortcuts,
        opening_keys: worker_engine && (keyboard || can_focus),
        ordered_keys,
        prepare_editor,
        select_text,
        field_selection,
        document_selection,
        range_frame,
        replace_text,
        context_menus,
        multi_window,
        host_commands,
        share,
        open_url,
        reveal,
        page_zoom,
        window_commands: exact_core_link::plan_uses_window_commands(plan),
        nav_chrome,
        navigation_scroll: nav_chrome && scroll && (viewport || has_prop(PropId::NavigationScroll)),
        header_search: nav_chrome && field && selection::header_search(plan),
        hrefs,
        drag_links: selection::drag_links(plan),
        local_drops: selection::local_drops(plan),
        spring_links: has_prop(PropId::Springload),
        material,
        box_shadow,
        gradient: exact_core_link::plan_uses_gradient(plan),
        text_selection,
        inline_paragraphs: markdown_reader || selection::inline_paragraphs(plan),
        transform,
        fades,
        transitions,
        layout_transitions,
        hover,
        pointer,
        mouse_press,
        field_keys,
        key_capture,
        editor_keys,
        focus_ring_override,
        video,
        video_controls,
        webview,
        prewarm_reader: webview && config.prewarm_reader,
        reader_loads,
        reader_messages: crate::reader::listeners(plan, exact_plan::EventKind::Message),
        reader_closes: crate::reader::listeners(plan, exact_plan::EventKind::Close),
        native_views,
        launch: config.launch.clone(),
        world_selector: exact_apple_tool::build::world_surface_selector(plan, "world"),
        worlds: false,
        origin: false,
        workspace: config.workspace.is_some(),
        captured,
        styled_measure: !no_std,
        no_std,
        tier2,
    }
}
