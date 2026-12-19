//! Plan-level capability selection for macOS Core products (`LLP 1252`, `LLP 1258.001`, `P9`).

use crate::MacosAppConfig;
use exact_apple_tool::selection::appkit::{
    node_has, plan_uses_form_controls, plan_uses_menu_placement, plan_uses_segments,
    plan_uses_window_links, uses_shared_editor, worker_font_weights,
};
use exact_apple_tool::{
    build::{scene_catalogue, CapturedInputs, CoreArchivePlan},
    selection,
};
use exact_plan::Plan;
use exact_schema::{NodeType, PropId, StyleId};

// The flags used to generate Swift links and the template's capability set
// come from one declaration. Destructure Core exhaustively so new archive
// inputs require a compatibility decision.
macro_rules! selection_flags {
    (
        core { $($core:ident: $linked:literal,)* }
        swift { $($flag:ident: $enabled:literal $(=> $name:literal)?,)* }
    ) => {
        /// Resolved single-archive build selection for a macOS Core product (`P11`).
        #[derive(Clone, Debug, Default)]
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
            pub(crate) fn emit_swift_flags(&self, swift: &mut String) {
                use std::fmt::Write;
                $(
                    $(writeln!(swift, "let {}: Bool = {}", $name, self.$flag).unwrap();)?
                )*
            }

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
        mac_selection: true,
        mac_replacements: false,
        mac_markdown: true,
        geometry_observers: true,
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
        typography: true => "macosHasTypography",
        custom_fonts: true,
        font_families: true,
        native_hints: true,
        scene_admission: true => "macosHasSceneAdmission",
        caret_color: true,
        appearance: true,
        visual_effects: true => "macosHasVisualEffects",
        snap: true => "macosHasSnap",
        scroll_indicators: true => "macosHasScrollIndicators",
        scroll_policy: true,
        scroll_positions: true,
        scroll_geometry: true,
        scroll: true => "macosHasScroll",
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
        test_identifiers: true => "macosHasTestIdentifiers",
        router: true => "macosHasRouter",
        route_sheets: true,
        route_inspectors: false,
        menus: true,
        dock: true,
        status_items: true,
        tooltips: true,
        tab_indices: true,
        return_presses: true,
        retain_focus: true,
        dialogs: true => "macosHasDialogs",
        dialog_commands: true,
        toggle_events: true => "macosHasToggleEvents",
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
        multi_window: true => "macosHasMultiWindow",
        host_commands: true,
        share: true,
        open_url: true,
        reveal: true,
        window_commands: true,
        page_zoom: true,
        nav_chrome: true => "macosHasNavChrome",
        navigation_scroll: true,
        header_search: true,
        hrefs: true => "macosHasHrefs",
        drag_links: true,
        local_drops: true,
        spring_links: true,
        material: true => "macosHasMaterial",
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
        origin: false => "macosUsesOrigin",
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
    let mut s = SelectedPlan {
        vectors: selection::native(plan, "Svg"),
        custom_fonts: exact_core_link::plan_uses_custom_fonts(plan),
        typography: selection::typography(plan) || exact_core_link::plan_uses_font_typography(plan),
        ..Default::default()
    };
    let images = selection::native(plan, "Image") || s.vectors;
    s.reveal = exact_core_link::plan_uses_element_scroll(plan);
    s.share = exact_core_plan::any_command(plan, |name, _| name == "share");
    s.open_url = exact_core_plan::open_url_required(plan);
    s.host_commands =
        exact_core_link::plan_uses_host_commands(plan) || s.reveal || s.share || s.open_url;
    s.multi_window = exact_core_link::plan_uses_open_window(plan)
        || !plan.route_windows.is_empty()
        || plan_uses_window_links(plan);
    s.scene_admission = selection::native(plan, "Head")
        || selection::landmarks(plan)
        || selection::colour_scopes(plan)
        || exact_core_link::plan_uses_set_scheme(plan);
    s.appearance = selection::appearance(plan);
    s.visual_effects = selection::visual_effects(plan);
    s.snap = selection::snap(plan);
    s.dialog_commands = exact_core_link::dialog_commands_required(plan);
    use PropId::{AccessibilityChecked, AccessibilityPressed, AccessibilitySelected};
    let has_props = |props: &[PropId]| selection::native_property(plan, props);
    let has_prop = |prop| has_props(&[prop]);
    let context_popover = has_prop(PropId::ContextPopover);
    use exact_plan::EventKind::*;
    let handles =
        |events: &[exact_plan::EventKind]| plan.handlers.iter().any(|h| events.contains(&h.event));
    s.toggle_events = handles(&[Toggle]);
    s.context_menus = context_popover || handles(&[Contextmenu]);
    s.tooltips = has_prop(PropId::Title);
    s.tab_indices = has_prop(PropId::TabIndex);
    s.return_presses = has_prop(PropId::ReturnPresses);
    s.retain_focus = has_prop(PropId::RetainFocus);
    s.shortcuts = has_prop(PropId::AccessibilityKeyShortcuts);
    s.menus =
        s.shortcuts || has_props(&[PropId::MenuPlacement, PropId::MenuRemove, PropId::MenuKeys]);
    s.dialogs = selection::alerts(plan) || s.dialog_commands || s.toggle_events || context_popover;
    s.form_controls = plan_uses_form_controls(plan);
    s.nav_chrome = selection::navigation_chrome(plan);
    s.hrefs = selection::hrefs(plan);
    s.material = exact_core_link::plan_uses_material(plan);
    s.box_shadow = exact_core_link::plan_uses_box_shadow(plan);
    s.fades = exact_core_link::plan_uses_animations(plan);
    (s.layout_transitions, s.transitions, s.transform) = selection::appkit::motion(plan);
    s.native_views = local_views || exact_core_link::plan_uses_native_views(plan);
    s.webview = crate::reader::selected(plan);
    s.reader_loads = crate::reader::listeners(plan, exact_plan::EventKind::Load);
    s.video = exact_core_link::plan_uses_video(plan);
    s.page_zoom = uses_page_zoom(plan);
    s.video_controls = s.video && exact_core_link::plan_uses_video_controls(plan);
    (s.window_content_insets, s.screen_insets) = selection::appkit_window_insets(plan);
    s.system_scheme = selection::reads_resource(plan, "exactViewport", &["prefersColorScheme"]);
    s.viewport = s.page_zoom
        || s.system_scheme
        || s.window_content_insets
        || s.screen_insets
        || selection::appkit_viewport(plan);
    s.mouse_press = plan.takes_mouse_record();
    let has_style = |id: StyleId| {
        plan.bindings
            .iter()
            .any(|b| b.kind == exact_plan::BindingKind::Style && b.id == id as u16)
    };
    s.pointer = handles(&[Pan, Pointerdown, Pointermove, Pointerup]) || has_style(StyleId::Cursor);
    s.hover = handles(&[Hover]);
    s.key_capture = handles(&[Keycapture]);
    s.field_keys = s.key_capture || handles(&[Key, Focus, Blur, Focusin, Focusout]);
    let text_input_has = |prop| node_has(plan, NodeType::TextInput, prop);
    let markdown_reader = node_has(plan, NodeType::Text, PropId::Markup);
    s.markdown_editor = text_input_has(PropId::Markup);
    s.focus_ring_override = config.store || exact_core_plan::uses_focus_ring_override(plan);
    s.growing_textarea = selection::growing_textarea(plan);
    s.image_events = exact_apple_tool::build::ImageEvents::select(plan, images, false);
    let command = |wanted: &str| exact_core_plan::any_command(plan, |name, _| name == wanted);
    let listens = |kind: NodeType| {
        exact_core_plan::native_tables::listeners(plan, Selectionchange)
            .any(|(_, node)| node.node_type == kind as u8)
    };
    s.field = selection::native(plan, "Field");
    s.text_selection = exact_core_plan::uses_text_selection(plan);
    s.range_frame = exact_core_plan::uses_range_frame(plan);
    s.replace_text = s.field && command("setRangeText");
    s.field_selection = s.field
        && (s.range_frame
            || command("setSelectionRange")
            || listens(NodeType::TextInput)
            || (s.replace_text && plan.takes_event_record(Input, 1)));
    s.document_selection = s.text_selection
        && (s.range_frame || command("removeAllRanges") || listens(NodeType::Text));
    let selection_input = s.field_selection || s.document_selection;
    let geometry_observers = handles(&[Resize, Intersect]);
    let native_input = s.hover || s.pointer || s.mouse_press || s.field_keys || geometry_observers;
    s.scroll_policy = has_props(&exact_schema::safe_area::SCROLL_PROPERTIES);
    s.scroll_geometry = selection::geometry_scroll(plan);
    let shown = selection_input
        || s.native_views
        || s.dialogs
        || s.form_controls
        || s.context_menus
        || native_input
        || s.hrefs;
    s.native_hints = shown
        || !plan.route_inspectors.is_empty()
        || s.scroll_geometry
        || s.scroll_policy
        || s.image_events.any()
        || s.growing_textarea
        || s.focus_ring_override
        || markdown_reader
        || s.markdown_editor
        || selection::native_hints(plan)
        || text_input_has(PropId::Type)
        || s.menus
        || s.tooltips
        || s.tab_indices
        || s.return_presses
        || s.retain_focus
        || s.scene_admission
        || s.host_commands
        || s.visual_effects
        || s.snap
        || s.nav_chrome
        || s.material
        || s.box_shadow
        || s.fades
        || s.transform
        || s.webview
        || s.video
        || s.viewport;

    s.scroll = selection::native(plan, "Scroll");
    s.textarea = selection::textarea(plan);
    s.tier2 = selection::needs_tier2_text(plan);
    s.test_identifiers = selection::test_identifiers(plan);
    s.router = plan.router.is_some();
    s.clock = selection::clock(plan);
    s.captured =
        CapturedInputs::for_plan(plan, s.clock || s.dialog_commands, s.scroll, false, shown);
    s.transport = !plan.fetches.is_empty();
    let piece = match s.captured {
        Some(c) if c.clock || s.scroll || native_input || s.dialog_commands => "inputs",
        Some(_) => "shown",
        None if s.transport => "transport",
        None => "session",
    };
    let catalogue = scene_catalogue(
        s.vectors,
        s.scene_admission,
        s.native_hints,
        s.typography,
        images,
    );
    let development = !release;
    let ibex_carrier = (!config.store || !config.store_sources.is_empty())
        && exact_core_plan::has_app_sources(plan);
    let bound_path = s.vectors
        && (0..plan.nodes.len() as u32).any(|i| exact_vector::lower::has_bound_path(plan, i));

    s.archive_plan = CoreArchivePlan {
        target: macos_target_triple().to_owned(),
        deployment_target: Some(config.minimum_os.clone()),
        development,
        catalogue,
        piece: piece.to_owned(),
        images,
        tier2: s.tier2,
        literal_colours: true,
        debug_info: release,
        appkit_host: true,
        mac_markdown: markdown_reader,
        mac_selection: selection_input,
        geometry_observers,
        host_requires_std: selection_input
            || s.webview
            || markdown_reader
            || s.markdown_editor
            || s.custom_fonts
            || s.multi_window
            || s.host_commands
            || s.test_identifiers,
        ibex_carrier,
        app_modules,
        app_module_views: local_views,
        wakelock: exact_core_plan::wakelock_required(plan),
        orientationlock: false,
        audio: false,
        clipboard_writer: exact_core_plan::clipboard_writer_required(plan),
        bound_path,
        date_picker: selection::date_picker(plan, false, false),
        wall_clock: selection::reads_wall_clock(plan),
        root_settings: plan.root_settings_required(),
        mac_store: config.store.then(|| "store.rs".into()),
        mac_store_sources: if config.store && config.store_sources.is_empty() {
            exact_core_plan::app_sources(plan)
        } else {
            config.store_sources.clone()
        },
        ..Default::default()
    };

    s.no_std = s.archive_plan.uses_no_std();
    // Every selected entry must accept a WorkerSession. Companions with
    // direct engine access stay on the ordinary captured session.
    s.virtual_lists = s.scroll && exact_core_plan::lists::uses_window(plan);
    s.worker_engine = config.worker_engine
        && release
        && s.scroll
        && !s.no_std
        && (s.virtual_lists || config.workspace.is_some());
    let keys = exact_core_plan::native_tables::key_listeners(plan);
    let keyboard = s.key_capture || s.shortcuts || keys.any;
    s.editor_keys = s.field && s.key_capture || keys.editor;
    s.select_text = s.host_commands && command("selectText");
    let can_focus = s.select_text
        || s.replace_text
        || selection::autofocus(plan)
        || (s.host_commands
            && exact_core_plan::any_command(plan, |name, argc| name == "focus" && argc != 0));
    s.prepare_editor = keyboard && can_focus && s.field && uses_shared_editor(plan);
    // A handler can remove its editor or change the first eligible listener
    // without issuing a focus command.
    s.ordered_keys = s.worker_engine
        && keyboard
        && (can_focus
            || s.editor_keys
            || (s.shortcuts && (s.field || keys.any))
            || keys.multiple
            || (s.host_commands
                && exact_core_plan::any_command(plan, |name, _| {
                    matches!(name, "focus" | "blur" | "setRangeText")
                })));
    s.archive_plan.mac_replacements = s.worker_engine && s.replace_text;
    s.archive_plan.mac_reader = s.worker_engine && s.webview;

    s.worker_font_weights = worker_font_weights(plan);
    s.font_families = s.custom_fonts || markdown_reader || has_style(StyleId::FontFamily);
    s.caret_color = s.field && has_style(StyleId::CaretColor);
    s.scroll_indicators = selection::scroll_indicators(plan);
    s.scroll_positions = has_props(&[PropId::ScrollLeft, PropId::ScrollTop]);
    s.pinned_headers = s.scroll && selection::pinned_headers(plan);
    s.grouped_rows = plan
        .bindings
        .iter()
        .any(|b| exact_core_plan::presentation::grouped_row(&b));
    s.native_chain = selection::native_chain(plan);
    s.opening_cover = s.worker_engine
        && s.viewport
        && exact_core_plan::native_tables::opening_viewport_cover(plan);
    s.keep_running = config.window.keep_running;
    s.accessory = config.accessory;
    s.window_name = selection::reads_resource(plan, exact_plan::page::SOURCE, &["name"]);
    s.window_page = plan
        .resources
        .iter()
        .any(|row| exact_core_plan::host_facts::reads_window(plan, row, None));
    s.symbol_paint = has_style(StyleId::SymbolRendering);
    s.image_edges = has_prop(PropId::SafeAreaExtend);
    s.recipient_fields = text_input_has(PropId::Multiple);
    s.tab_strips = plan_uses_segments(plan, "tablist", "tab", AccessibilitySelected);
    s.radio_strips = plan_uses_segments(plan, "radiogroup", "radio", AccessibilityChecked);
    s.choice_states = has_props(&[
        AccessibilityChecked,
        AccessibilityPressed,
        AccessibilitySelected,
    ]);
    s.vector_metrics = s.vectors && exact_core_plan::native_tables::bound_vector_metrics(plan);
    s.frame_timers = plan.timers.iter().any(|t| t.frame);
    s.heading = selection::heading(plan);
    s.route_inspectors = !plan.route_inspectors.is_empty();
    s.route_sheets = s.router && selection::route_sheets(plan);
    s.dock = s.menus && plan_uses_menu_placement(plan, "dock");
    s.status_items = s.menus && plan_uses_menu_placement(plan, "status");
    s.opening_keys = s.worker_engine && (keyboard || can_focus);
    s.window_commands = exact_core_link::plan_uses_window_commands(plan);
    s.navigation_scroll =
        s.nav_chrome && s.scroll && (s.viewport || has_prop(PropId::NavigationScroll));
    s.header_search = s.nav_chrome && s.field && selection::header_search(plan);
    s.drag_links = selection::drag_links(plan);
    s.local_drops = selection::local_drops(plan);
    s.spring_links = has_prop(PropId::Springload);
    s.gradient = exact_core_link::plan_uses_gradient(plan);
    s.inline_paragraphs = markdown_reader || selection::inline_paragraphs(plan);
    s.prewarm_reader = s.webview && config.prewarm_reader;
    s.reader_messages = crate::reader::listeners(plan, exact_plan::EventKind::Message);
    s.reader_closes = crate::reader::listeners(plan, exact_plan::EventKind::Close);
    s.launch = config.launch.clone();
    s.world_selector = exact_apple_tool::build::world_surface_selector(plan, "world");
    s.workspace = config.workspace.is_some();
    s.styled_measure = !s.no_std;
    s
}
