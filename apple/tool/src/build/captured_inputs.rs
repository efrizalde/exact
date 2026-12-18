use std::path::PathBuf;

#[derive(Clone, Copy, Debug)]
pub struct CapturedInputs {
    pub clock: bool,
    pub shown: bool,
}

pub struct LinkSelection {
    pub native: bool,
    pub reports: bool,
    pub development: bool,
    pub inspect: bool,
    pub companion: bool,
    pub accessible: bool,
    pub navigation: bool,
    pub core_in_app: bool,
    pub styled: bool,
    pub worker: bool,
}

impl CapturedInputs {
    pub fn for_plan(
        plan: &exact_plan::Plan,
        clock: bool,
        scroll: bool,
        companion: bool,
        host_shown: bool,
    ) -> Option<Self> {
        use exact_plan::EventKind;
        let shown = host_shown
            || super::sharing::uses_share(plan)
            || crate::selection::alerts(plan)
            || crate::selection::hrefs(plan)
            || ["Field", "Range", "Switch", "Date", "Time"]
                .iter()
                .any(|kind| crate::selection::native(plan, kind))
            || exact_core_link::plan_uses_native_views(plan)
            || exact_core_link::plan_uses_refresh(plan)
            || plan.handlers.iter().any(|h| {
                super::swift_hooks::is_gesture_commit(h.event)
                    || matches!(
                        h.event,
                        EventKind::Press
                            | EventKind::Input
                            | EventKind::Change
                            | EventKind::Key
                            | EventKind::Hover
                            | EventKind::Load
                            | EventKind::Error
                            | EventKind::Message
                            | EventKind::Submit
                    )
            });
        (clock || shown || scroll || companion).then_some(Self { clock, shown })
    }

    pub fn emit_worlds(self, header: &mut String, swift: &mut String) {
        let prefix = self.prefix();
        *header += &format!(
            "bool {prefix}set_surface_record(void *, const uint8_t *, size_t, const uint8_t *, size_t);\n             bool {prefix}take_surface_message(void *, const uint8_t **, size_t *, const uint8_t **, size_t *);\n"
        );
        *swift += &format!(
            "let exact_session_set_surface_record = {prefix}set_surface_record\n             let exact_session_take_surface_message = {prefix}take_surface_message\n"
        );
    }

    pub fn emit_identifiers(self, header: &mut String, swift: &mut String, worker: bool) {
        let symbol = format!(
            "{}identifiers",
            if worker {
                "exact_worker_"
            } else {
                self.prefix()
            }
        );
        *header += &format!(
            "ExactIdentifierCursor *{symbol}(void *, ExactIdentifierCursor *, void *, ExactIdentifierReceive);\n"
        );
        *swift += &format!("let exact_session_identifiers = {symbol}\n");
    }

    pub fn emit(
        self,
        header: &mut String,
        swift: &mut String,
        LinkSelection {
            native,
            reports,
            development,
            inspect,
            companion,
            accessible,
            navigation,
            core_in_app,
            styled,
            worker,
        }: LinkSelection,
    ) {
        let mut emit = |selected, name: &str, result: &str, args: &str| {
            if selected {
                let override_ = matches!(
                    name,
                    "take"
                        | "free"
                        | "acknowledge"
                        | "refuse"
                        | "press"
                        | "text"
                        | "native"
                        | "run"
                        | "run_shown"
                        | "shown_identity"
                        | "wake"
                );
                let mut symbol = format!(
                    "{}{name}",
                    if worker {
                        "exact_worker_"
                    } else if companion && override_ {
                        self.image_prefix()
                    } else {
                        self.prefix()
                    }
                );
                if companion && !worker && name == "take" {
                    if accessible {
                        symbol += "_accessible";
                    }
                    if reports {
                        symbol += "_paired";
                    }
                }
                *header += &format!("{result} {symbol}({args});\n");
                *swift += &format!("let exact_session_{name} = {symbol}\n");
            }
        };
        emit(true, "open", "bool", "void *, const uint8_t *, size_t");
        emit(true, "resize", "bool", "void *, float, float, float");
        emit(true, "back", "bool", "void *");
        emit(true, "dismiss_modal", "bool", "void *, uint64_t, uint32_t");
        emit(
            navigation,
            "set_webpage_origin",
            "void",
            "void *, const uint8_t *, size_t",
        );
        emit(navigation, "set_dual_screen", "void", "void *, bool");
        emit(
            navigation,
            "set_fold_geometry",
            "void",
            "void *, bool, uint32_t, uint32_t",
        );
        for (name, args) in [
            ("attach_inspector", "void *, uint64_t, ExactContentOwnerId, bool"),
            ("update_owner", "void *, ExactContentOwnerId, const ExactOwnerSample *"),
            ("update_owner_with_keyboard", "void *, ExactContentOwnerId, const ExactOwnerSample *, float"),
            ("update_controller", "void *, ExactContentOwnerId, const ExactOwnerSample *, float, float, const float *"),
            ("set_modal_bounds", "void *, uint32_t, float, float"),
        ] {
            emit(navigation, name, "int32_t", args);
        }
        for (name, args) in [
            ("update_controller_chain", "void *, ExactContentOwnerId, const ExactOwnerSample *, float, float, const float *, const ExactLayoutRegions *, const ExactNativeBand *, size_t"),
            ("update_controller_regions", "void *, ExactContentOwnerId, const ExactOwnerSample *, float, float, const float *, const ExactLayoutRegions *"),
        ] {
            emit(navigation && native, name, "int32_t", args);
        }
        emit(
            navigation,
            "target_id",
            "const uint8_t *",
            "void *, size_t *",
        );
        emit(navigation, "sync_auth_fence", "bool", "void *");
        emit(
            navigation,
            "take_window_intent",
            "uint32_t",
            "void *, const uint8_t **, size_t *, const uint8_t **, size_t *, bool *, uint64_t *",
        );
        emit(
            navigation,
            "export_nav",
            "const uint8_t *",
            "void *, size_t *",
        );
        emit(
            navigation,
            "restore_nav",
            "bool",
            "void *, const uint8_t *, size_t",
        );
        emit(
            core_in_app && !styled,
            "create_in_app",
            "void *",
            "void *, uint64_t, bool, bool, float, float, float, ExactMeasure, void *, const uint8_t *, size_t, void *, void (*)(void *), void (*)(void *)",
        );
        emit(
            core_in_app && styled,
            "create_styled_in_app",
            "void *",
            "void *, uint64_t, bool, bool, float, float, float, ExactStyledMeasure, void *, const uint8_t *, size_t, void *, void (*)(void *), void (*)(void *)",
        );
        emit(true, "run", "bool", "void *");
        emit(true, "take", "void *", "void *");
        emit(true, "free", "void", "void *");
        emit(true, "error", "const uint8_t *", "void *, size_t *");
        emit(true, "url", "const uint8_t *", "void *, size_t *");
        emit(
            true,
            "acknowledge",
            "bool",
            "void *, const ExactSceneAcknowledgement *",
        );
        emit(
            true,
            "refuse",
            "bool",
            "void *, const ExactSceneAcknowledgement *",
        );
        emit(
            inspect || development,
            "drive",
            "const uint8_t *",
            "void *, const uint8_t *, size_t, size_t *",
        );
        emit(inspect || development, "keep_turns", "void", "void *");
        emit(true, "fixtures", "bool", "void *, const uint8_t *, size_t");
        emit(
            development,
            "development_sites",
            "bool",
            "void *, const uint8_t *, size_t",
        );
        emit(
            reports,
            "scrolled",
            "bool",
            "void *, uint64_t, uint32_t, const ExactSceneTarget *, double, double, bool",
        );
        emit(
            reports,
            "scroll_quiet",
            "bool",
            "void *, uint32_t, double *, double *",
        );
        emit(reports, "scroll_interactive", "void", "void *, bool");
        emit(
            reports,
            "take_renewed",
            "void",
            "void *, void *, void (*)(void *, uint32_t)",
        );
        emit(
            native && self.shown,
            "native",
            "bool",
            "void *, const ExactSceneTarget *, const ExactShownIdentity *, uint32_t, uint64_t, const uint8_t *, size_t, bool *",
        );
        // Worker sessions only accept posted input. Direct viewport and
        // decision queries require a synchronous session.
        let native = native && !worker;
        emit(
            native,
            "native_decision",
            "bool",
            "void *, ExactSceneNativeDecision *",
        );
        for (name, args) in [
            (
                "resize_with_insets",
                "void *, float, float, float, ExactSafeAreaInsets",
            ),
            ("resize_with_sample", "void *, const ExactViewportSample *"),
            ("keyboard_settled", "void *, float"),
            (
                "update_view_geometry",
                "void *, uint64_t, ExactContentOwnerId, const ExactLayoutRegions *, const ExactSafeAreaInsets *",
            ),
            (
                "update_scroll_geometry",
                "void *, uint64_t, ExactContentOwnerId, const ExactSafeAreaInsets *",
            ),
            (
                "resize_placed",
                "void *, const ExactViewportSample *, float",
            ),
            (
                "resize_placed_chain",
                "void *, const ExactViewportSample *, float, const ExactNativeBand *, size_t",
            ),
        ] {
            emit(native, name, "int32_t", args);
        }
        emit(
            native,
            "column_rects",
            "size_t",
            "void *, ExactColumnRect *, size_t",
        );
        emit(
            native,
            "next_view_geometry",
            "uint8_t",
            "void *, size_t *, ExactContentOwnerId *",
        );
        emit(
            native,
            "next_scroll_geometry",
            "bool",
            "void *, size_t *, ExactContentOwnerId *",
        );
        for (name, output) in [
            ("scroll_terms", "ExactScrollTerms"),
            ("scroll_padding", "ExactSafeAreaInsets"),
            ("scroll_clearance", "ExactScrollClearance"),
            ("navigation_clearance", "ExactNavigationClearance"),
        ] {
            let args = format!("void *, uint64_t, uint32_t, {output} *");
            emit(native, name, "bool", &args);
        }
        emit(native, "viewport_cover", "bool", "void *");
        emit(native, "viewport_layout_pass", "uint64_t", "void *");
        emit(self.clock, "live_clock", "bool", "void *, ExactNow");
        if self.clock {
            emit(
                true,
                "deadline",
                "bool",
                "void *, double, double *, double *, ExactArmedDeadline **",
            );
            emit(
                true,
                "wake",
                "bool",
                "void *, const ExactArmedDeadline *, double, bool *",
            );
        }
        if self.shown {
            emit(
                native,
                "alert_target",
                "bool",
                "void *, const ExactSceneTarget *",
            );
            emit(true, "run_shown", "bool", "void *, bool *");
            emit(true, "shown_identity", "ExactShownIdentity *", "void *");
            emit(
                true,
                "press",
                "bool",
                "void *, const ExactSceneTarget *, const ExactShownIdentity *, bool *",
            );
            emit(
                true,
                "text",
                "bool",
                "void *, const ExactSceneTarget *, const ExactShownIdentity *, const uint8_t *, size_t, bool *",
            );
        }
        if companion {
            let prefix = self.image_prefix();
            if reports {
                *header += &format!(
                    "bool {prefix}scrolled(void *, uint64_t, const ExactSceneTarget *, double, double, bool);\n"
                );
                *swift += &format!("let exact_images_scrolled = {prefix}scrolled\n");
            }
            *header += &format!(
                "bool {prefix}sizes(void *, const ExactSceneNaturalImageSize *, size_t, const uint8_t *, size_t);\n"
            );
            *swift += &format!("let exact_images_sizes = {prefix}sizes\n");
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct DialogEntries {
    prefix: &'static str,
    pub commands: bool,
    pub guards: bool,
    resident: bool,
}

impl DialogEntries {
    pub fn for_plan(
        plan: &exact_plan::Plan,
        canvas: bool,
        resident: bool,
        companion: bool,
    ) -> Option<Self> {
        if canvas {
            return None;
        }
        // The resident executable is shared by stamped plans. Its constructor selects
        // the carrier from the delivered plan before the first open.
        let commands = resident || exact_core_plan::dialog_commands_required(plan);
        let guards = resident || exact_core_plan::back_guards_required(plan);
        (commands || guards).then_some(Self {
            prefix: if companion {
                "exact_images_clock_shown_"
            } else {
                "exact_clock_shown_"
            },
            commands,
            guards,
            resident,
        })
    }

    pub fn emit(self, create: &mut String, header: &mut String, swift: &mut String) {
        let prefix = self.prefix;
        if !self.resident {
            create.push_str(if self.commands {
                "_dialogs"
            } else {
                "_back_guards"
            });
        }
        if self.commands {
            *header += &format!(
                "bool {prefix}acknowledge_dialogs(void *, const ExactSceneAcknowledgement *, void *, void (*)(void *, uint32_t, bool));\n\
                 void {prefix}set_presented_dialogs(void *, const uint32_t *, size_t);\n"
            );
            *swift += &format!(
                "let takeDialogCommands = {prefix}acknowledge_dialogs\n\
                 let publishDialogStack = {prefix}set_presented_dialogs\n"
            );
        }
    }
}

#[test]
fn date_picker_in_a_scroll_without_handlers_needs_shown_input() {
    let plan = contract::compile(
        "component App:\n  view:\n    scroll height=120:\n      input type=\"date\" aria-label=\"Due\"\n",
    )
    .unwrap();
    let scroll = crate::selection::native(&plan, "Scroll");
    assert!(scroll && plan.handlers.is_empty());
    let captured = CapturedInputs::for_plan(&plan, false, scroll, false, false).unwrap();
    assert!(captured.shown);
}

#[test]
fn image_take_selects_paired_only_when_reports_selected() {
    let inputs = CapturedInputs {
        clock: true,
        shown: true,
    };
    for (reports, accessible, expected) in [
        (false, false, "exact_images_clock_shown_take"),
        (false, true, "exact_images_clock_shown_take_accessible"),
        (true, false, "exact_images_clock_shown_take_paired"),
        (
            true,
            true,
            "exact_images_clock_shown_take_accessible_paired",
        ),
    ] {
        let (mut header, mut swift) = (String::new(), String::new());
        inputs.emit(
            &mut header,
            &mut swift,
            LinkSelection {
                native: false,
                reports,
                development: false,
                inspect: false,
                companion: true,
                accessible,
                navigation: false,
                core_in_app: false,
                styled: false,
                worker: false,
            },
        );
        assert!(
            swift.contains(&format!("let exact_session_take = {expected}\n")),
            "reports={reports} accessible={accessible}: {swift}"
        );
    }
}

#[test]
fn dialog_products_select_their_constructor_and_acknowledgement_together() {
    let compile = |path| contract::compile_path(&crate::root().join(path)).unwrap();
    let ordinary = compile("apple/tool/tests/navigation_forms/dialog_commands.contract");
    let forms = compile("apps/navigation-forms/app.contract");
    let hello = compile("apps/hello/app.contract");
    assert!(DialogEntries::for_plan(&hello, false, false, false).is_none());
    assert!(DialogEntries::for_plan(&forms, true, false, false).is_none());
    assert!(crate::selection::native(&forms, "Image"));
    assert!(!crate::selection::native(&ordinary, "Image"));
    for (plan, companion, prefix) in [
        (&ordinary, false, "exact_clock_shown_"),
        (&forms, true, "exact_images_clock_shown_"),
    ] {
        let dialogs = DialogEntries::for_plan(plan, false, false, companion)
            .expect("each publication selects its own dialog acknowledgement");
        let mut create = format!("{prefix}create_styled_inputs");
        let mut header = String::new();
        let mut swift = String::new();
        dialogs.emit(&mut create, &mut header, &mut swift);
        assert_eq!(create, format!("{prefix}create_styled_inputs_dialogs"));
        assert!(header.contains(&format!("{prefix}acknowledge_dialogs")));
        assert!(header.contains(&format!("{prefix}set_presented_dialogs")));
        assert_eq!(
            swift,
            format!(
                "let takeDialogCommands = {prefix}acknowledge_dialogs\n\
                     let publishDialogStack = {prefix}set_presented_dialogs\n"
            )
        );
    }
}

#[test]
fn back_guard_products_use_the_ordinary_acknowledgement() {
    let plan = contract::compile(include_str!(
        "../../tests/navigation_forms/guard_only.contract"
    ))
    .unwrap();
    for (companion, prefix) in [
        (false, "exact_clock_shown_"),
        (true, "exact_images_clock_shown_"),
    ] {
        let selected = DialogEntries::for_plan(&plan, false, false, companion).unwrap();
        assert!(selected.guards && !selected.commands);
        for kind in [
            "create",
            "create_styled",
            "create_inputs",
            "create_styled_inputs",
        ] {
            let mut constructor = format!("{prefix}{kind}");
            let mut header = String::new();
            let mut swift = String::new();
            selected.emit(&mut constructor, &mut header, &mut swift);
            assert_eq!(constructor, format!("{prefix}{kind}_back_guards"));
            assert!(header.is_empty() && swift.is_empty());
        }
    }
}

#[test]
fn uikit_focus_commands_bind_only_the_core_turn_and_revision_drains() {
    for (action, attribute) in [
        ("focus(\"search\")", ""),
        ("blur()", ""),
        ("setScheme(\"dark\")", ""),
        ("saved = \"done\"", ""),
        ("saved = \"done\"", "autofocus=true"),
        ("blur()", "autofocus=true"),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  state saved = \"\"\n  action edit\n    {action}\n  view\n    column\n      input id=\"search\" value=saved aria-label=\"Editor\" {attribute}\n      button press=edit\n        text \"Go\"\n"
        )).unwrap();
        let (mut header, mut swift, mut sources) = (String::new(), String::new(), Vec::new());
        emit_field_entries(
            &mut sources,
            &mut header,
            &mut swift,
            FieldEntries {
                origin: None,
                canvas: false,
                selected: CapturedInputs::for_plan(&plan, false, false, false, false),
                companion: true,
                submit: false,
                completion: false,
                commands: exact_core_link::plan_uses_field_commands(&plan),
                autofocus: crate::selection::autofocus(&plan),
                image_queue_probe: false,
                secure: false,
                shown: true,
            },
        );
        let expected = action.starts_with("focus") || action == "blur()";
        assert_eq!(
            sources.iter().any(|p| p.ends_with("FieldAutofocus.swift")),
            !attribute.is_empty()
        );
        assert_eq!(
            sources.iter().any(|p| p.ends_with("FieldFocus.swift")),
            expected || !attribute.is_empty()
        );
        for entry in ["take_host_commands", "acknowledge_host_commands"] {
            let symbol = format!("exact_clock_shown_{entry}");
            assert_eq!(header.contains(&symbol), expected, "{action}: {header}");
            assert_eq!(swift.contains(&symbol), expected, "{action}: {swift}");
        }
        assert_eq!(
            sources.iter().any(|p| p.ends_with("FieldCommands.swift")),
            expected
        );
    }
}

#[test]
fn secure_field_text_links_follow_the_compiled_type() {
    for (kind, secure) in [
        ("\"text\"", false),
        ("\"password\"", true),
        ("(revealed ? \"text\" : \"password\")", true),
    ] {
        for (content, symbol) in [
            ("", "exact_clock_shown_text_with_capture"),
            (
                "      image \"symbol:star\"\n",
                "exact_images_clock_shown_text_with_capture",
            ),
        ] {
            let plan = contract::compile(&format!(
                "component App\n  state revealed = false\n  state saved = \"\"\n  action save(value: string)\n    saved = value\n  view\n    column\n      input type={kind} value=saved change=save aria-label=\"Editor\"\n{content}"
            ))
            .unwrap();
            let (mut header, mut swift) = (String::new(), String::new());
            emit_field_entries(
                &mut Vec::new(),
                &mut header,
                &mut swift,
                FieldEntries {
                    origin: None,
                    canvas: false,
                    selected: CapturedInputs::for_plan(&plan, false, false, false, false),
                    companion: crate::selection::native(&plan, "Image"),
                    submit: false,
                    completion: false,
                    commands: false,
                    autofocus: false,
                    image_queue_probe: false,
                    secure: crate::selection::secure_field_text(&plan),
                    shown: true,
                },
            );
            assert_eq!(header.contains(symbol), secure, "{kind}: {header}");
            assert_eq!(swift.contains(symbol), secure, "{kind}: {swift}");
        }
    }
    let plan = contract::compile(
        "component App\n  view\n    text \"exact_clock_shown_text_with_capture\"\n",
    )
    .unwrap();
    assert!(!crate::selection::secure_field_text(&plan));
}

#[test]
fn canvas_capture_requires_the_secure_field_and_shown_text() {
    for (secure, shown) in [(false, false), (true, false), (false, true), (true, true)] {
        let (mut header, mut swift) = (String::new(), String::new());
        emit_field_entries(
            &mut Vec::new(),
            &mut header,
            &mut swift,
            FieldEntries {
                origin: None,
                canvas: true,
                selected: None,
                companion: false,
                submit: false,
                completion: false,
                commands: false,
                autofocus: false,
                image_queue_probe: false,
                secure,
                shown,
            },
        );
        let symbol = "exact_canvas_post_text_with_capture";
        assert_eq!(header.contains(symbol), secure && shown);
        assert_eq!(swift.contains(symbol), secure && shown);
        assert_eq!(swift.contains("func postFieldText"), shown);
        assert_eq!(swift.contains("var isSecure = false"), secure && shown);
        assert_eq!(
            swift.contains("var capture = FieldCapture()"),
            secure && shown
        );
    }
}

pub(super) struct FieldEntries {
    /// The view entries' prefix of an origin product, whose session is its origin's view.
    pub origin: Option<&'static str>,
    pub canvas: bool,
    pub selected: Option<CapturedInputs>,
    pub companion: bool,
    pub submit: bool,
    pub completion: bool,
    pub commands: bool,
    pub autofocus: bool,
    pub image_queue_probe: bool,
    pub secure: bool,
    pub shown: bool,
}

pub(super) fn add_event_sources(
    sources: &mut Vec<PathBuf>,
    plan: &exact_plan::Plan,
    fields: bool,
    all_events: bool,
    other_native: bool,
) {
    use exact_plan::EventKind::{Blur, Focus};
    let observe = fields
        && (all_events
            || crate::selection::field_handles(plan, Focus)
            || crate::selection::field_handles(plan, Blur));
    if observe {
        sources.push(crate::root().join("apple/swift/FieldEvents.swift"));
    }
    if observe || other_native {
        sources.push(crate::root().join("apple/swift/NativeInput.swift"));
    }
}

impl super::swift_hooks::SwiftHooks {
    pub(crate) fn select_header_search(&mut self, search: bool, sources: &mut Vec<PathBuf>) {
        if self.owner.inspector && self.window_host {
            sources.push(crate::root().join("apple/swift/Inspector.swift"));
        }
        self.header_search =
            search && self.field && self.window_host && !self.worker_engine && !self.canvas;
        if self.header_search {
            sources.push(crate::root().join("apple/swift/HeaderSearch.swift"));
            sources.push(crate::root().join("apple/swift/SearchFont.swift"));
            if self.owner.search_detail {
                sources.push(crate::root().join("apple/swift/SearchResults.swift"));
            }
        }
    }
}

pub(super) fn no_header_search(swift: &mut String) {
    swift.push_str(
            "@MainActor @inline(__always) func prepareHeaderSearch(_ host: SessionView, _ scene: Snapshot, _ revision: Revision, _ changed: Bool, _ touched: inout Set<UInt32>, _ gates: inout Set<UInt32>, _ geometry: inout [UInt32]) {}\n\
             @MainActor @inline(__always) func applySearchGate(_ view: UIView, _ scene: Snapshot, _ node: ExactSceneNode) {}\n\
             @MainActor @inline(__always) func nativeSearchField(_ view: UIView?) -> Bool { false }\n\
             @MainActor @inline(__always) func preserveSearchFont(_ field: UITextField, _ scene: Snapshot, _ id: UInt32) -> Bool { false }\n\
             @MainActor @inline(__always) func searchKeyboardDefaults(_ field: UITextField, _ keyboard: inout UIKeyboardType, _ correction: inout UITextAutocorrectionType) {}\n\
             @MainActor @inline(__always) func searchFieldOwner(_ field: UITextField) -> SessionView? { nil }\n"
        );
}

pub(super) fn add_editor_sources(
    sources: &mut Vec<PathBuf>,
    keyboard: bool,
    insets: bool,
    textarea: bool,
) {
    for (selected, name) in [
        (keyboard, "KeyboardHost"),
        (insets, "InsetTextField"),
        (textarea, "TextArea"),
    ] {
        if selected {
            sources.push(crate::root().join(format!("apple/swift/{name}.swift")));
        }
    }
}

pub(super) fn emit_field_entries(
    sources: &mut Vec<PathBuf>,
    header: &mut String,
    swift: &mut String,
    FieldEntries {
        origin,
        canvas,
        selected,
        companion,
        submit,
        completion,
        commands,
        autofocus,
        image_queue_probe,
        secure,
        shown,
    }: FieldEntries,
) {
    let root = crate::root();
    sources.push(root.join("apple/swift/Field.swift"));
    if submit {
        sources.push(root.join("apple/swift/FieldSubmit.swift"));
    }
    let prefix = if let Some(origin) = origin {
        origin
    } else if canvas {
        "exact_canvas_"
    } else {
        let inputs = selected.expect("a UIKit field selects the shown-input session");
        if commands || autofocus {
            sources.push(root.join("apple/swift/FieldFocus.swift"));
        }
        if autofocus {
            sources.push(root.join("apple/swift/FieldAutofocus.swift"));
        }
        if commands {
            super::sharing::emit_drain(Some(inputs), sources, header, swift);
        }
        if companion {
            inputs.image_prefix()
        } else {
            inputs.prefix()
        }
    };
    *header += &format!("bool {prefix}field_edit_queued(void *, uint32_t, uint32_t);\n");
    if image_queue_probe {
        assert!(companion && !canvas);
        *header += "bool exact_clock_shown_field_edit_queued(void *, uint32_t, uint32_t);\n";
        *swift += &format!(
            "let exact_session_field_edit_queued = argument(\"--applier-seed\") == \"image-field-engine-only\" ? exact_clock_shown_field_edit_queued : {prefix}field_edit_queued\n"
        );
    } else {
        *swift += &format!("let exact_session_field_edit_queued = {prefix}field_edit_queued\n");
    }
    let capture_symbol = (secure && shown).then(|| {
        if canvas {
            "exact_canvas_post_text_with_capture".into()
        } else {
            format!("{prefix}text_with_capture")
        }
    });
    emit_field_capture(header, swift, shown, capture_symbol, submit);
    if completion && !canvas && !companion {
        assert!(shown);
        sources.push(root.join("apple/swift/FieldCompletion.swift"));
        if !submit {
            sources.push(root.join("apple/swift/FieldCompletionReturn.swift"));
        }
        emit_field_completion_entries(header, swift, selected.is_some_and(|inputs| inputs.clock));
    }
    *swift += "extension SessionView { @inline(__always) func discardFieldDraft<T>(_ id: T, retainingCapture: Bool) {} }\n";
    if !submit {
        *swift += "extension SessionView { func rememberFieldDelivery(_ id: UInt32, _ value: String) {}; func settleFieldDelivery(_ id: UInt32, _ field: UITextField) {}; func clearRecycledFieldSubmit(_ field: UITextField) {} }\n";
        return;
    }
    let symbol = if canvas {
        "exact_canvas_post_submit".into()
    } else {
        format!("{prefix}submit")
    };
    *header += &format!(
        "bool {symbol}(void *, const ExactSceneTarget *, const ExactShownIdentity *, bool *);\n"
    );
    *swift += &format!("let postFieldSubmit = {symbol}\n");
}

fn emit_field_completion_entries(header: &mut String, swift: &mut String, clock: bool) {
    if clock {
        *header += "bool exact_clock_shown_field_completed_with_cursor(void *, const ExactSceneTarget *, const ExactShownIdentity *, uint32_t, uint32_t, uint32_t, const uint8_t *, size_t, bool, bool *, size_t *);\n";
        *header += "bool exact_clock_shown_field_verdict(void *, uint32_t, size_t *, bool *);\n";
        *swift += "let postFieldCompletion = exact_clock_shown_field_completed_with_cursor\n";
        *swift += r#"
func readFieldCompletion(_ session: UnsafeMutableRawPointer, _ interaction: UInt32,
    _ cursor: inout Int, _ reported: Bool?) -> Bool? {
  var accepted = false
  return exact_clock_shown_field_verdict(session, interaction, &cursor, &accepted) ? accepted : nil
}
"#;
    } else {
        *header += "bool exact_clock_shown_field_completed(void *, const ExactSceneTarget *, const ExactShownIdentity *, uint32_t, uint32_t, uint32_t, const uint8_t *, size_t, bool, bool *);\n";
        *swift += r#"
func postFieldCompletion(_ session: UnsafeMutableRawPointer, _ target: UnsafePointer<ExactSceneTarget>,
    _ owner: OpaquePointer, _ generation: UInt32, _ interaction: UInt32, _ offset: UInt32,
    _ bytes: UnsafePointer<UInt8>?, _ count: Int, _ secure: Bool,
    _ queued: UnsafeMutablePointer<Bool>, _ cursor: UnsafeMutablePointer<Int>) -> Bool {
  exact_clock_shown_field_completed(session, target, owner, generation, interaction, offset,
      bytes, count, secure, queued)
}
func readFieldCompletion(_ session: UnsafeMutableRawPointer, _ interaction: UInt32,
    _ cursor: inout Int, _ reported: Bool?) -> Bool? { reported }
"#;
    }
}

fn emit_field_capture(
    header: &mut String,
    swift: &mut String,
    shown: bool,
    symbol: Option<String>,
    submit: bool,
) {
    let storage = if symbol.is_some() {
        "  var capture = FieldCapture()\n"
    } else {
        ""
    };
    *swift += &format!(
        "struct FieldComposition {{\n  var candidate: String?\n  var atAssignment: String?\n{storage}  var settlementText: String? {{ atAssignment ?? candidate }}\n}}\n"
    );
    *swift += if symbol.is_some() {
        "struct FieldCapture {
  var isSecure = false
  @inline(__always) static func editing(_ field: UITextField, allowed: Bool, marked: Bool) -> Self {
    allowed || marked ? Self().extending(field) : Self()
  }
  @inline(__always) func extending(_ field: UITextField) -> Self {
    Self(isSecure: isSecure || field.isSecureTextEntry)
  }
}
@inline(__always) func fieldComposition(_ text: String, _ capture: FieldCapture) -> FieldComposition {
  FieldComposition(candidate: text, capture: capture)
}
extension SessionView {
  func compositionCapture(_ id: UInt32, extending capture: FieldCapture) -> FieldCapture {
    if let held = composingFields[id]?.capture, held.isSecure { return held }
    return capture
  }
  func retainCompositionCapture(_ id: UInt32, _ capture: FieldCapture) {
    if capture.isSecure && composingFields[id]?.capture.isSecure == false {
      composingFields[id]?.capture = capture
    }
  }
  func clearCompositionCapture(_ id: UInt32) {
    if composingFields[id]?.capture.isSecure == true { composingFields[id]?.capture = FieldCapture() }
  }
  @inline(__always) func consumeQueuedFieldCapture(_ id: UInt32, _ capture: FieldCapture) {
    if capture.isSecure, let field = views[id] as? UITextField,
      field.markedTextRange == nil
    {
      clearCompositionCapture(id)
    }
  }
}
"
    } else {
        "struct FieldCapture {
  @inline(__always) var isSecure: Bool { false }
  @inline(__always) init(isSecure _: Bool = false) {}
  @inline(__always) static func editing(_ field: UITextField, allowed: Bool, marked: Bool) -> Self {
    Self()
  }
  @inline(__always) func extending(_ field: UITextField) -> Self { self }
}
@inline(__always) func fieldComposition(_ text: String, _ capture: FieldCapture) -> FieldComposition {
  FieldComposition(candidate: text)
}
extension SessionView {
  @inline(__always) func compositionCapture(_ id: UInt32, extending capture: FieldCapture) -> FieldCapture {
    capture
  }
  @inline(__always) func retainCompositionCapture(_ id: UInt32, _ capture: FieldCapture) {}
  @inline(__always) func clearCompositionCapture(_ id: UInt32) {}
  @inline(__always) func consumeQueuedFieldCapture(_ id: UInt32, _ capture: FieldCapture) {}
}
"
    };
    emit_unposted_field_capture(swift, symbol.is_some() && submit);
    if !shown {
        return;
    }
    *swift += "@inline(__always) func postFieldText(
  _ session: UnsafeMutableRawPointer, _ target: UnsafePointer<ExactSceneTarget>,
  _ identity: OpaquePointer, _ bytes: UnsafePointer<UInt8>?, _ count: Int,
  _ capture: FieldCapture, _ queued: UnsafeMutablePointer<Bool>
) -> Bool {
";
    if let Some(symbol) = symbol {
        *header += &format!(
            "bool {symbol}(void *, const ExactSceneTarget *, const ExactShownIdentity *, const uint8_t *, size_t, bool, bool *);\n"
        );
        *swift += &format!(
            "  return {symbol}(session, target, identity, bytes, count, capture.isSecure, queued)\n"
        );
    } else {
        *swift += "  return exact_session_text(session, target, identity, bytes, count, queued)\n";
    }
    *swift += "}\n";
}

fn emit_unposted_field_capture(swift: &mut String, selected: bool) {
    *swift += if selected {
        "private enum UnpostedFieldCapture {
  static let key = unsafeBitCast(UnpostedFieldCapture.self, to: UnsafeRawPointer.self)
}
extension SessionView {
  func holdUnpostedFieldCapture(_ id: UInt32, _ field: UITextField, _ composition: FieldComposition) {
    let readers = SceneFlag.fieldInput | SceneFlag.fieldSubmit
    guard composition.capture.isSecure, let settled = composition.settlementText,
      let node = snapshot?.node(id), node.flags & readers == readers
    else { return }
    worked(\"unposted-capture-check\", id)
    let value = field.text ?? \"\"
    guard !settled.utf8.elementsEqual(value.utf8) else { return }
    objc_setAssociatedObject(field, UnpostedFieldCapture.key, value, .OBJC_ASSOCIATION_COPY_NONATOMIC)
  }
  func unpostedFieldCapture(_ field: UITextField, matching value: String) -> FieldCapture? {
    worked(\"unposted-capture-lookup\", UInt32(clamping: field.tag))
    let held = objc_getAssociatedObject(field, UnpostedFieldCapture.key) as? String
    return held?.utf8.elementsEqual(value.utf8) == true ? FieldCapture(isSecure: true) : nil
  }
  func clearUnpostedFieldCapture(_ field: UITextField) {
    objc_setAssociatedObject(field, UnpostedFieldCapture.key, nil, .OBJC_ASSOCIATION_COPY_NONATOMIC)
  }
}
"
    } else {
        "extension SessionView {
  @inline(__always) func holdUnpostedFieldCapture(_ id: UInt32, _ field: UITextField, _ composition: FieldComposition) {}
  @inline(__always) func unpostedFieldCapture(_ field: UITextField, matching value: String) -> FieldCapture? { nil }
  @inline(__always) func clearUnpostedFieldCapture(_ field: UITextField) {}
}
"
    };
}

pub(super) fn emit_installers(
    header: &mut String,
    swift: &mut String,
    canvas: bool,
    resident: bool,
    selected: [bool; 5],
) {
    if !selected.contains(&true) {
        *swift += "@inline(__always) func installAppInputs(_ session: UnsafeMutableRawPointer) -> Bool { true }\n";
        return;
    }
    let prefix = if canvas {
        "exact_canvas_"
    } else {
        "exact_clock_shown_"
    };
    let calls = selected
        .into_iter()
        .zip([
            "install_field_policy",
            "install_field_submit",
            "install_key_receiver",
            "install_hover_receiver",
            "install_gesture_receiver",
        ])
        .filter(|(selected, _)| *selected)
        .map(|(_, name)| {
            *header += &format!("bool {prefix}{name}(void *);\n");
            let install = format!("{prefix}{name}(session)");
            if resident && name == "install_field_submit" {
                format!(
                    "((((try? loadBundledPlan()).map {{ $0.withUnsafeBytes {{ exact_session_plan_flags($0.bindMemory(to: UInt8.self).baseAddress, $0.count) }} }} ?? 0) & 32) == 0 || {install})",
                )
            } else {
                install
            }
        })
        .collect::<Vec<_>>()
        .join(" && ");
    *swift += &format!(
        "func installAppInputs(_ session: UnsafeMutableRawPointer) -> Bool {{ {calls} }}\n"
    );
}

// Compile the same flags and select the same piece as the link. The companion cases
// still carry a clock-capable runner even when the plan selects no wake handler.
pub(super) fn check_clock(
    clock: bool,
    capture: Option<CapturedInputs>,
    archive: &str,
    args: &[String],
) -> crate::Result<()> {
    let defines = |flag| {
        args.windows(2)
            .any(|pair| pair[0] == "-D" && pair[1] == flag)
    };
    if defines("CLOCK") != clock
        || defines("CAPTURED_CLOCK") != clock
        || capture.is_some_and(|capture| capture.clock != clock)
        || match archive {
            "image_reports" => false,
            "images" | "inputs" | "vectors" => !clock,
            _ => clock,
        }
    {
        return Err(format!(
            "Swift clock and {archive} archive disagree with the plan clock selection"
        )
        .into());
    }
    Ok(())
}

#[test]
fn compile_clock_check_refuses_divergent_flags_and_archives() {
    let flags = crate::strings(&["-D", "CLOCK", "-D", "CAPTURED_CLOCK"]);
    let inputs = Some(CapturedInputs {
        clock: true,
        shown: true,
    });
    assert!(check_clock(true, inputs, "inputs", &flags).is_ok());
    let wrong_swift = check_clock(true, inputs, "inputs", &flags[..2]).unwrap_err();
    assert!(wrong_swift
        .to_string()
        .contains("disagree with the plan clock selection"));
    let wrong_archive = check_clock(true, inputs, "shown", &flags).unwrap_err();
    assert!(wrong_archive
        .to_string()
        .contains("disagree with the plan clock selection"));
    assert!(check_clock(false, None, "images_shown", &[]).is_ok());
    assert!(check_clock(false, None, "vectors", &[])
        .unwrap_err()
        .to_string()
        .contains("disagree with the plan clock selection"));
}

#[cfg(test)]
#[path = "guard_selection_tests.rs"]
mod guard_selection;

#[cfg(test)]
mod field_observation_selection {
    use super::*;

    const NATIVE: &str = "exact_canvas_post_native";
    const CANVAS_HEADER: &str = include_str!("../../../include/Canvas.h");
    const COMMON_HEADER: &str = include_str!("../../../include/Session.h");
    const NATIVE_SWIFT: &str = include_str!("../../../swift/NativeInput.swift");
    const FIELD_SWIFT: &str = include_str!("../../../swift/Field.swift");

    fn check_ordinary(header: &str, swift: &str) -> Result<(), &'static str> {
        // Session.h declares a general native door, not a field observation producer.
        // Canvas uses its own native door with a focus or blur event kind.
        if header.contains(NATIVE) || swift.contains(NATIVE) {
            return Err("an ordinary field selects the Canvas focus entry");
        }
        if [header, swift].iter().any(|text| {
            [
                "_post_composition",
                "_report_composition",
                "_post_focus",
                "_report_focus",
            ]
            .iter()
            .any(|entry| text.contains(entry))
        }) {
            return Err("an ordinary field selects a composition or focus observation entry");
        }
        Ok(())
    }

    #[test]
    fn uikit_field_listeners_use_the_shared_native_input_entry() {
        use exact_plan::EventKind::{Blur, Focus};
        let canvas_call = NATIVE_SWIFT
            .lines()
            .find(|line| line.contains(NATIVE))
            .unwrap();
        assert!(CANVAS_HEADER.contains(&format!(
            "bool {NATIVE}(void *, const ExactSceneTarget *, const ExactShownIdentity *"
        )));
        assert!(canvas_call.contains(&format!("{NATIVE}(")));
        assert!(FIELD_SWIFT.contains("textInputFocus(input, focused: true)"));
        assert!(FIELD_SWIFT.contains("textInputFocus(field, focused: false)"));
        let plan_source = r#"component App
  state text = ""
  action edit(value: string)
    text = value
  action focused
    text = "focus"
  action blurred
    text = "blur"
  view
    column
"#;
        let mut count = 0;
        for (handlers, focus) in [
            ("input=edit", false),
            ("change=edit", false),
            ("input=edit change=edit", false),
            ("type=\"password\" input=edit", false),
            ("input=edit focus=focused blur=blurred", true),
            (
                "input=edit aria-label=\"Draft\"\n      input change=edit",
                false,
            ),
        ] {
            for image in [false, true] {
                let mut source = format!(
                    "{plan_source}      input value=text {handlers} aria-label=\"Field\"\n"
                );
                if image {
                    source.push_str("      image \"assets/sample.png\" aria-label=\"Picture\"\n");
                }
                let plan = contract::compile(&source).unwrap();
                let field = crate::selection::native(&plan, "Field");
                let companion = crate::selection::native(&plan, "Image");
                assert!(field);
                assert_eq!(companion, image);
                assert_eq!(crate::selection::field_handles(&plan, Focus), focus);
                assert_eq!(crate::selection::field_handles(&plan, Blur), focus);
                let mut sources = Vec::new();
                add_event_sources(&mut sources, &plan, field, false, false);
                for name in ["FieldEvents.swift", "NativeInput.swift"] {
                    assert_eq!(
                        sources.iter().any(|path| path.ends_with(name)),
                        focus,
                        "{handlers}"
                    );
                }
                assert!(crate::selection::kind_refusals(&plan, false).is_empty());
                assert!(crate::selection::style_refusals(&plan).is_empty());
                crate::recorded_canvas::check_plan(&plan).unwrap();

                for (development, clock) in
                    [(false, false), (true, false), (false, true), (true, true)]
                {
                    let ((mut header, mut swift), _) =
                        crate::selection::swift_registry(&plan.encode()).unwrap();
                    header.insert_str(0, COMMON_HEADER);
                    let selected =
                        CapturedInputs::for_plan(&plan, clock, false, companion, false).unwrap();
                    selected.emit(
                        &mut header,
                        &mut swift,
                        LinkSelection {
                            native: crate::selection::native_hints(&plan)
                                || crate::selection::field_policy(&plan),
                            reports: false,
                            development,
                            inspect: false,
                            companion,
                            accessible: false,
                            navigation: false,
                            core_in_app: false,
                            styled: false,
                            worker: false,
                        },
                    );
                    if companion {
                        let (image_header, image_swift) =
                            super::super::images::image_api(false).unwrap();
                        header += &image_header;
                        swift += &image_swift;
                    }
                    emit_field_entries(
                        &mut Vec::new(),
                        &mut header,
                        &mut swift,
                        FieldEntries {
                            origin: None,
                            canvas: false,
                            selected: Some(selected),
                            companion,
                            submit: false,
                            completion: crate::selection::field_completion(&plan),
                            commands: false,
                            autofocus: false,
                            image_queue_probe: false,
                            secure: crate::selection::secure_field_text(&plan),
                            shown: selected.shown,
                        },
                    );
                    let prefix = if companion {
                        selected.image_prefix()
                    } else {
                        selected.prefix()
                    };
                    if focus {
                        assert!(
                            swift.contains(&format!("let exact_session_native = {prefix}native"))
                        );
                    }
                    assert!(header.contains(&format!("{prefix}text(")));
                    assert!(swift.contains(&format!("let exact_session_text = {prefix}text")));
                    assert!(swift.contains("func postFieldText"));
                    let completion = handlers == "input=edit change=edit" && !companion;
                    assert_eq!(
                        header.contains("exact_clock_shown_field_completed"),
                        completion
                    );
                    assert_eq!(
                        swift.contains("func postFieldCompletion("),
                        completion && !clock
                    );
                    assert_eq!(
                        header.contains("exact_clock_shown_field_verdict"),
                        completion && clock
                    );
                    assert_eq!(swift.contains("func readFieldCompletion("), completion);
                    check_ordinary(&header, &swift).unwrap_or_else(|reason| {
                        panic!("{handlers}, image={image}, development={development}: {reason}")
                    });
                    count += 1;
                }
            }
        }
        assert_eq!(count, 48);
        for field in ["input", "textarea"] {
            for handler in ["focus=focused", "blur=blurred"] {
                let plan = contract::compile(&format!(
                    "{plan_source}      {field} {handler} aria-label=\"Field\"\n"
                ))
                .unwrap();
                let mut sources = Vec::new();
                add_event_sources(&mut sources, &plan, true, false, true);
                assert!(crate::selection::field_policy(&plan));
                assert_eq!(
                    sources
                        .iter()
                        .filter(|s| s.ends_with("NativeInput.swift"))
                        .count(),
                    1
                );
                assert!(sources.iter().any(|s| s.ends_with("FieldEvents.swift")));
            }
        }
        let refused = Err("an ordinary field selects the Canvas focus entry");
        assert_eq!(check_ordinary(CANVAS_HEADER, ""), refused);
        assert_eq!(check_ordinary("", canvas_call), refused);
    }
}

#[cfg(test)]
mod turn_record_selection {
    use super::*;

    fn emit(clock: bool, companion: bool, inspect: bool, development: bool) -> (String, String) {
        let mut header = String::new();
        let mut swift = String::new();
        CapturedInputs { clock, shown: true }.emit(
            &mut header,
            &mut swift,
            LinkSelection {
                native: true,
                reports: companion,
                development,
                inspect,
                companion,
                accessible: companion,
                navigation: false,
                core_in_app: false,
                styled: false,
                worker: false,
            },
        );
        (header, swift)
    }

    fn drive_links((header, swift): &(String, String)) -> (bool, bool) {
        (
            header.lines().any(|line| line.contains("_drive(")),
            swift
                .lines()
                .any(|line| line.starts_with("let exact_session_drive = ")),
        )
    }

    #[test]
    fn captured_products_select_turn_record_inspection_only_outside_device_release() {
        for clock in [false, true] {
            for companion in [false, true] {
                for (simulator, development) in [(false, false), (true, false), (false, true)] {
                    let selected = emit(clock, companion, simulator, development);
                    let (header, swift) = &selected;
                    assert!(
                        header.contains("_open(") && swift.contains("let exact_session_open = ")
                    );
                    assert_eq!(header.contains("_deadline("), clock);
                    assert_eq!(swift.contains("let exact_images_sizes = "), companion);
                    let wanted = simulator || development;
                    assert_eq!(swift.contains("let exact_session_keep_turns = "), wanted);
                    assert_eq!(
                        drive_links(&selected),
                        (wanted, wanted),
                        "drive declaration and Swift binding: clock={clock}, companion={companion}, simulator={simulator}, development={development}"
                    );
                }
            }
        }
    }

    #[test]
    fn canvas_clock_links_do_not_emit_a_turn_record_reader() {
        use super::super::canvas::{self, CanvasProduct};

        for clock in [false, true] {
            let canvas = CanvasProduct {
                archive: Default::default(),
                rust_flags: String::new(),
                rust_features: String::new(),
                drawers: Vec::new(),
                fixture: false,
                images: false,
                clock,
                field_events: false,
                secure_field: false,
                field_change: false,
                field_submit: false,
                field_keys: false,
                hover: false,
                accessibility_hidden: false,
                status_announcements: false,
                authored_inert: false,
                prompt_fields: false,
            };
            let mut header = canvas::header();
            let mut swift = String::new();
            canvas.emit_clock(&mut header, &mut swift);
            assert!(header.contains("#define ExactCanvas"));
            assert_eq!(header.contains("exact_canvas_deadline("), clock);
            assert_eq!(swift.contains("let exact_session_deadline = "), clock);
            assert_eq!(drive_links(&(header, swift)), (false, false));
        }
    }

    #[test]
    fn captured_navigation_products_link_window_and_in_app_abi_only_when_selected() {
        let inputs = CapturedInputs {
            clock: true,
            shown: true,
        };
        let (mut plain_h, mut plain_s) = (String::new(), String::new());
        inputs.emit(
            &mut plain_h,
            &mut plain_s,
            LinkSelection {
                native: true,
                reports: false,
                development: false,
                inspect: false,
                companion: false,
                accessible: false,
                navigation: false,
                core_in_app: false,
                styled: false,
                worker: false,
            },
        );
        assert!(!plain_h.contains("take_window_intent"));
        assert!(!plain_h.contains("update_owner"));
        assert!(!plain_s.contains("exact_session_create_in_app"));

        let (mut nav_h, mut nav_s) = (String::new(), String::new());
        inputs.emit(
            &mut nav_h,
            &mut nav_s,
            LinkSelection {
                native: true,
                reports: false,
                development: false,
                inspect: false,
                companion: false,
                accessible: false,
                navigation: true,
                core_in_app: true,
                styled: false,
                worker: false,
            },
        );
        for sym in [
            "exact_session_target_id",
            "exact_session_set_modal_bounds",
            "exact_session_update_owner",
            "exact_session_update_owner_with_keyboard",
            "exact_session_update_controller",
            "exact_session_update_controller_regions",
            "exact_session_update_controller_chain",
            "exact_session_next_view_geometry",
            "exact_session_update_view_geometry",
            "exact_session_next_scroll_geometry",
            "exact_session_update_scroll_geometry",
            "exact_session_scroll_terms",
            "exact_session_scroll_padding",
            "exact_session_scroll_clearance",
            "exact_session_navigation_clearance",
            "exact_session_take_window_intent",
            "exact_session_sync_auth_fence",
            "exact_session_export_nav",
            "exact_session_restore_nav",
            "exact_session_create_in_app",
        ] {
            assert!(nav_s.contains(sym), "missing Swift alias {sym}");
        }
        assert!(nav_h.contains("exact_clock_shown_create_in_app("));
        assert!(nav_h.contains("exact_clock_shown_take_window_intent("));

        let (mut styled_h, mut styled_s) = (String::new(), String::new());
        inputs.emit(
            &mut styled_h,
            &mut styled_s,
            LinkSelection {
                native: true,
                reports: false,
                development: false,
                inspect: false,
                companion: false,
                accessible: false,
                navigation: true,
                core_in_app: true,
                styled: true,
                worker: false,
            },
        );
        assert!(styled_s.contains("exact_session_create_styled_in_app"));
        assert!(styled_h.contains("exact_clock_shown_create_styled_in_app("));
    }
}
