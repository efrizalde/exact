//! Swift compiler invocation assembly, linker flags, and executable verification
//! helpers extracted from `build.rs`.
use super::*;

impl swift_hooks::SwiftHooks {
    pub(super) fn emit_media_hooks(&self, out: &mut String) {
        use std::fmt::Write;
        if self.video || self.audio {
            let kind = match (self.audio, self.video) {
                (true, true) => "view.audioType(id) ?? SceneVideoView.self",
                (true, false) => "SceneAudioView.self",
                _ => "SceneVideoView.self",
            };
            let on_audio = |body: &'static str| if self.audio { body } else { "" };
            let on_video = |body: &'static str| if self.video { body } else { "" };
            let sync = on_audio("view.syncAudio(id)\n");
            let stop = on_audio("(child as? SceneAudioView)?.stop()\n");
            let dispose = on_audio(
                "for case let audio as SceneAudioView in view.views.values { audio.stop() }\n",
            );
            writeln!(out, "@MainActor @inline(__always) func videoViewType(_ view: SessionView, _ id: UInt32) -> UIView.Type? {{ {kind} }}
@MainActor @inline(__always) func videoFace(_ view: SessionView, _ id: UInt32) {{ {sync}{} }}
@MainActor @inline(__always) func retireVideo(_ view: SessionView, _ child: UIView, keepingDisplay: Bool) {{ {stop}{} }}
@MainActor @inline(__always) func disposeVideoViews(_ view: SessionView) {{ {dispose}{} }}
@MainActor @inline(__always) func resetRecycledVideo(_ view: SessionView, _ child: UIView) {{ {stop}{} }}",
                on_video("view.syncVideoFace(id)"),
                on_video("view.retireVideoView(child, keepingDisplay: keepingDisplay)"),
                on_video("view.disposeAllVideoViews()"),
                on_video("view.resetRecycledVideoView(child)")).unwrap();
        }
        if self.video {
            out.push_str(
                "@MainActor @inline(__always) func clipVideoCornersHook(_ view: SessionView, _ id: UInt32, _ layer: CALayer?) { view.clipVideoCorners(id, layer) }\n\
                 @MainActor @inline(__always) func isVideoViewHook(_ view: SessionView, _ child: UIView) -> Bool { child is SceneVideoView }\n",
            );
        }
    }

    pub(super) fn emit_scroll_links(&self, out: &mut String) {
        out.push_str(if self.typography {
            "@inline(__always) func isScrollLabel(_ type: UIView.Type) -> Bool { type == PlatformLabel.self || type == PlainTypographyLabel.self }\n"
        } else {
            "@inline(__always) func isScrollLabel(_ type: UIView.Type) -> Bool { type == PlatformLabel.self }\n"
        });
        if self.owner.scroll_drag_start {
            out.push_str(
                r#"@MainActor func scrollDragStartHook(_ view: SessionView, _ id: UInt32) {
  guard let snapshot = view.snapshot, let row: ExactSceneScrollExtent = snapshot.row(id, .scrollextent),
    row.drag_start != 0, let target = snapshot.nativeTarget(id) else { return }
  view.nativeInput(target, .scrolldragstart)
}
"#,
            );
        }
        if self.scroll && self.native_hints {
            out.push_str(include_str!("../../../swift/ScrollPositionAxes.swift"));
            out.push_str(include_str!("../../../swift/ScrollPosition.swift"));
        } else {
            out.push_str(
                "struct ScrollPositionWrites {
  @inline(__always) init(_ revision: Revision, _ snapshot: Snapshot, replacing ids: [UInt32]) {}
  @inline(__always) func apply(to host: SessionView) {}
}
",
            );
        }
    }

    pub(super) fn select_foreground_blur(
        &self,
        plan: &exact_plan::Plan,
        universal: bool,
        out: &mut String,
        sources: &mut Vec<PathBuf>,
    ) {
        if universal || exact_core_link::plan_uses_foreground_blur(plan) {
            sources.push(root().join("apple/foreground/ForegroundBlur.swift"));
            if self.images {
                out.push_str("extension SceneImageView: ImageBlurSurface {}\n");
            }
            if self.tier2_text {
                sources.push(root().join("apple/foreground/BlurredGlyphTextView.swift"));
            } else {
                out.push_str("@MainActor @inline(__always) func foregroundGlyphType(_ base: UIView.Type) -> UIView.Type { base }\n");
            }
            out.push_str("@MainActor func foregroundTextType(_ host: SessionView, _ id: UInt32, _ base: UIView.Type) -> UIView.Type { host.blurLabelType(id, base) }\n@MainActor func applyForegroundBlur(_ host: SessionView, _ id: UInt32) { host.configureBlurLabel(id) }\n");
        } else {
            out.push_str("@MainActor @inline(__always) func foregroundTextType(_ host: SessionView, _ id: UInt32, _ base: UIView.Type) -> UIView.Type { base }\n@MainActor @inline(__always) func applyForegroundBlur(_ host: SessionView, _ id: UInt32) {}\n");
        }
    }
}

pub(super) fn select_system_bars(
    sources: &mut Vec<PathBuf>,
    plan: &exact_plan::Plan,
    reloadable: bool,
) {
    if reloadable || exact_apple_stamp::classify::system_bars(plan) {
        sources.push(root().join("apple/system-bars/SystemBars.swift"));
    }
}

pub(super) fn text_sources(
    sources: &mut Vec<PathBuf>,
    text_styles: bool,
    typography: bool,
    plan: &exact_plan::Plan,
    reloadable: bool,
) -> bool {
    if text_styles {
        sources.extend(
            ["TextStyle", "TextMeasurement"]
                .map(|name| root().join(format!("apple/swift/{name}.swift"))),
        );
        let sizing = if typography {
            "TextMeasureTypography"
        } else {
            "TextMeasureLabel"
        };
        sources.push(root().join(format!("apple/swift/{sizing}.swift")));
    }
    if typography {
        sources.push(root().join("apple/swift/Typography.swift"));
        if reloadable
            || plan.bindings.iter().any(|b| {
                b.kind == exact_plan::BindingKind::Style
                    && b.id == exact_schema::StyleId::TextBoxTrim as u16
            })
        {
            sources.push(root().join("apple/swift/TextBox.swift"));
        }
    }
    let text = exact_schema::NodeType::Text as u8;
    let controls = reloadable
        || plan.nodes.iter().filter(|n| n.node_type == text).any(|n| {
            let href = n.bindings.iter().map(|id| plan.binding(id)).any(|b| {
                b.kind == exact_plan::BindingKind::Prop && b.id == exact_schema::PropId::Href as u16
            });
            let press = n
                .handlers
                .iter()
                .any(|id| plan.handler(id).event == exact_plan::EventKind::Press);
            (href || press)
                && exact_core_plan::ancestor_nodes(plan, n.parent, n.arm)
                    .iter()
                    .any(|&id| plan.node(id).node_type == text)
        });
    if controls {
        sources.push(root().join("apple/selection/InlineControls.swift"));
        let layout = root().join("apple/swift/TextSelectionLayout.swift");
        if !sources.contains(&layout) {
            sources.push(layout);
        }
    }
    controls
}

pub(super) const REFRESH_HOOKS: &str = "\
@MainActor @inline(__always) func refreshFaceHook(_ view: SessionView, _ id: UInt32) { view.syncRefresh(id) }
@MainActor @inline(__always) func flushPendingBeginRefreshingHook(_ view: SessionView) { view.flushPendingBeginRefreshing() }
@MainActor @inline(__always) func beginRefreshPostedTurnHook(_ view: SessionView) -> UInt64 { view.beginRefreshPostedTurn() }
@MainActor @inline(__always) func reconcileRefreshHost(_ view: SessionView, _ turn: UInt64) { view.reconcileRefresh(completedTurn: turn) }
@MainActor @inline(__always) func retireRefreshHook(_ view: SessionView, _ id: UInt32, _ child: UIView, _ keepingDisplay: Bool) { view.retireRefresh(id, child, keepingDisplay: keepingDisplay) }
@MainActor @inline(__always) func resetRecycledRefreshHook(_ view: SessionView, _ id: UInt32, _ child: UIView) { view.resetRecycledRefresh(id, child) }
@MainActor @inline(__always) func closeRefreshHost(_ view: SessionView) { view.detachRefreshHost() }
@MainActor @inline(__always) func isRefreshControlHook(_: SessionView, _ view: UIView) -> Bool { view is UIRefreshControl }
@MainActor @inline(__always) func hasRefreshControl(_: SessionView, _ scroll: UIScrollView) -> Bool { scroll.refreshControl != nil }
";

/// `Switch.swift`'s hooks. The nearest authored `accent-color` tints the on track, and
/// `auto` keeps the system's; a product without colour scopes reads none.
pub(super) fn switch_hooks(colour_scopes: bool) -> String {
    let accent = if colour_scopes {
        "var at = Int64(id); while at >= 0 { if let scope: ExactSceneColourScope = snapshot.row(UInt32(at), .colourscope), let accent = SceneScopeAccent(rawValue: scope.accent), accent != .inherit { return accent == .rgba ? packedControlColour(scope.light, scope.dark) : nil }; at = snapshot.parent(at) }; return nil"
    } else {
        "nil"
    };
    format!(
        "extension SessionView {{ func switchAccent(_ snapshot: Snapshot, _ id: UInt32) -> UIColor? {{ {accent} }} }}
"
    )
}

#[derive(Default)]
pub(super) struct OptInHosts {
    pub radio_segments: bool,
    pub video: bool,
    pub native_views: bool,
    pub select_control: bool,
    pub slider: bool,
    pub switch_control: bool,
    pub file_picker: bool,
    pub date_picker: crate::selection::DatePickers,
    pub material: bool,
    pub box_shadow: bool,
    pub uses_transform: bool,
    pub transform: bool,
    pub scroll_edge: bool,
    pub refresh: bool,
    pub motion: bool,
    pub native_tab_bar: bool,
    pub custom_fonts: bool,
    pub app_fonts: Vec<String>,
}

impl OptInHosts {
    pub(super) fn needs_shown_input(&self, dialogs: bool) -> bool {
        dialogs || self.native_views
    }
}

pub(super) fn select_opt_in_hosts(
    plan: &exact_plan::Plan,
    app_dir: &Path,
    canvas: bool,
    resident: bool,
    dynamic_core: bool,
    sources: &mut Vec<PathBuf>,
    own: &mut core_product::Selected,
) -> Result<OptInHosts> {
    if own.audio {
        sources.push(root().join("apple/video/Audio.swift"));
    }
    let host = |used: bool, name: &str| -> Result<bool> {
        if canvas && used {
            return Err(format!(
                "plans combining Canvas and {name} are not yet supported on Apple"
            )
            .into());
        }
        Ok(!canvas && (resident || used))
    };
    let video = host(exact_core_link::plan_uses_video(plan), "<video>")?;
    if video {
        sources.push(root().join("apple/video/VideoView.swift"));
        if resident || exact_core_link::plan_uses_video_controls(plan) {
            sources.push(root().join("apple/video/PlaybackControls.swift"));
        }
    }
    own.packages = native_views::select(plan, app_dir, canvas, resident)?;
    if own.module_host {
        own.packages.enable_installed_abi();
    }
    let native_views = own.packages.views;
    let select_control = crate::selection::select_control(plan, canvas, resident || dynamic_core);
    let slider = crate::selection::slider(plan, canvas, resident || dynamic_core);
    let switch_control = crate::selection::switch_control(plan, canvas, resident || dynamic_core);
    let file_picker = crate::selection::file_picker(plan, canvas, resident || dynamic_core);
    let date_picker = crate::selection::DatePickers::select(plan, canvas, resident || dynamic_core);
    let radio_segments = resident || dynamic_core || crate::selection::radio_segments(plan);
    let material = host(
        exact_core_link::plan_uses_material(plan),
        "native glass/materials",
    )?;
    for (selected, source) in [
        (radio_segments, "apple/controls/RadioSegments.swift"),
        (native_views, "apple/native-views/NativeViewHost.swift"),
        (select_control, "apple/swift/Select.swift"),
        (slider, "apple/swift/Slider.swift"),
        (switch_control, "apple/swift/Switch.swift"),
        (
            file_picker || date_picker.day,
            "apple/swift/PickerButton.swift",
        ),
        (file_picker, "apple/scene/PickedFiles.swift"),
        (file_picker, "apple/swift/FilePicker.swift"),
        (date_picker.any(), "apple/scene/PickerValue.swift"),
        (date_picker.day, "apple/swift/DatePicker.swift"),
        (date_picker.time, "apple/swift/TimePicker.swift"),
        (material, "apple/glass/ButtonConfiguration.swift"),
        (material, "apple/glass/GlassHost.swift"),
    ] {
        if selected {
            sources.push(root().join(source));
        }
    }
    let uses_transform = crate::selection::uses_box_transforms(plan);
    let (box_shadow, transform, scroll_edge) = swift_hooks::window_hooks::attach_effect_hosts(
        plan,
        canvas,
        resident,
        dynamic_core,
        uses_transform,
        sources,
    );
    let motion = super::motion::select(plan, canvas, resident, dynamic_core, sources)?;
    if motion && box_shadow {
        sources.push(root().join("apple/motion/ShadowExit.swift"));
    }
    let refresh = host(exact_core_link::plan_uses_refresh(plan), "pull-to-refresh")?
        || (!canvas && dynamic_core);
    let native_tab_bar = host(
        exact_core_link::plan_uses_native_tab_bar(plan),
        "native UITabBarController",
    )?;
    let app_fonts = exact_apple_stamp::plist::collect_bundled_fonts(app_dir, plan);
    let uses_custom_fonts = !app_fonts.is_empty()
        || exact_core_link::plan_uses_custom_fonts(plan)
        || exact_core_link::plan_uses_font_typography(plan);
    let custom_fonts = resident || dynamic_core || uses_custom_fonts;
    for (selected, source) in [
        (refresh, "apple/refresh/RefreshHost.swift"),
        (native_tab_bar, "apple/tabs/TabBarHost.swift"),
        (custom_fonts, "apple/fonts/FontsHost.swift"),
    ] {
        if selected {
            sources.push(root().join(source));
        }
    }
    Ok(OptInHosts {
        radio_segments,
        video,
        native_views,
        select_control,
        slider,
        switch_control,
        file_picker,
        date_picker,
        material,
        box_shadow,
        uses_transform,
        transform,
        scroll_edge,
        refresh,
        motion,
        native_tab_bar,
        custom_fonts,
        app_fonts,
    })
}

/// Resident templates and the reference executable have no per-app deployment target.
pub(super) fn deployment_target(
    simulator: bool,
    app: Option<&contract::Manifest>,
) -> Result<(String, String)> {
    const FLOOR: &str = "16.0";
    let minimum_os = match app {
        Some(manifest) => exact_apple_stamp::plist::minimum_os(manifest, Some(FLOOR))
            .map_err(|error| error.to_string())?,
        None => FLOOR.into(),
    };
    let suffix = if simulator { "-simulator" } else { "" };
    Ok((format!("arm64-apple-ios{minimum_os}{suffix}"), minimum_os))
}

pub(super) struct SwiftLinkInputs<'a> {
    pub clipboard_writer: bool,
    pub shared_host: bool,
    pub app: &'a str,
    pub app_dir: &'a Path,
    pub manifest: &'a contract::Manifest,
    pub out: &'a Path,
    pub bundle: &'a Path,
    pub executable: &'a Path,
    pub names: &'a publication::ProductNames,
    pub identifier: &'a str,
    pub sdk_name: &'a str,
    pub sdk: &'a str,
    pub triple: &'a str,
    pub minimum_os: &'a str,
    pub swift_cache_root: &'a Path,
    pub archive_root: &'a Path,
    pub options: Options,
    pub platform: &'a str,
    pub flavor: &'a str,
    pub compile_only: bool,
    pub unused: bool,
    pub observed: bool,
    pub launch_marks: bool,
    pub launch_link: bool,
    pub notes_checks: bool,
    pub multiple_scenes: bool,
    pub resident: Option<(&'a str, &'a Path, ResidentKind)>,
    pub canvas_product: Option<&'a canvas::CanvasProduct>,
    pub origin: Option<&'a origin::Origin>,
    pub probe: Option<origin_product::Probe<'a>>,
    pub selected_inputs: Option<captured_inputs::CapturedInputs>,
    pub app_worlds: &'a BTreeMap<String, String>,
    pub two_contacts: bool,
    pub delivery_json: Option<&'a [u8]>,
    pub auth: Option<&'a str>,
    pub own: &'a core_product::Selected,
    pub images: bool,
    pub image_load: bool,
    pub video: bool,
    pub native_views: bool,
    pub select_control: bool,
    pub slider: bool,
    pub switch_control: bool,
    pub file_picker: bool,
    pub date_picker: crate::selection::DatePickers,
    pub material: bool,
    pub box_shadow: bool,
    pub transform: bool,
    pub scroll_edge: bool,
    pub refresh: bool,
    pub motion: bool,
    pub native_tab_bar: bool,
    pub custom_fonts: bool,
    pub app_fonts: &'a [String],
    pub vectors: bool,
    pub sdui: bool,
    pub canvas: bool,
    pub canvas_images: bool,
    pub native_hints: bool,
    pub scene_admission: bool,
    pub field_change: bool,
    pub has_acceptance: bool,
    pub scroll: bool,
    pub accessibility_hidden: bool,
    pub reports: bool,
    pub image_reports: bool,
    pub clock: bool,
    pub heading: bool,
    pub button: bool,
    pub field: bool,
    pub field_policy: bool,
    pub field_input: bool,
    pub field_keys: bool,
    pub hover: bool,
    pub appearance: bool,
    pub box_paint: bool,
    pub text_styles: bool,
    pub typography: bool,
    pub alerts: bool,
    pub dialog_commands: bool,
    pub back_guards: bool,
    pub prompt_fields: bool,
    pub visual_effects: bool,
    pub snap: bool,
    pub nav_chrome: bool,
    pub hrefs: bool,
    pub viewport: bool,
    pub keyboard_host: bool,
    pub document_head: bool,
    pub landmarks: bool,
    pub status_announcements: bool,
    pub authored_inert: bool,
    pub colour_scopes: bool,
    pub image_control_hit: bool,
    pub accessibility: bool,
    pub test_identifiers: bool,
    pub navigation: bool,
    pub routed_paint: bool,
    pub nested_paging_fixture: bool,
    pub scene_admission_acceptance: bool,
    pub dialog_access_fixture: bool,
    pub nav_pop_acceptance: bool,
    pub native_callback_acceptance: bool,
    pub session_archive: Option<SessionArchive>,
    pub ibex_carrier: bool,
    pub companion: bool,
    pub input_catalogue: bool,
    pub request_catalogue: bool,
}

pub(super) fn compile_and_link(
    ctx: &SwiftLinkInputs<'_>,
    mut sources: Vec<PathBuf>,
    action: BuildAction<'_>,
) -> Result<Option<Product>> {
    let Options {
        simulator,
        development,
        reference,
    } = ctx.options;
    let bridge = if reference {
        "#include \"Clock.h\"\n"
    } else {
        "#include \"Session.h\"\n#include \"Links.h\"\n#include \"Clock.h\"\n"
    };
    let mut bridge = if ctx.resident.is_some() {
        format!(
            "{bridge}#include \"{}\"\n",
            root().join("apple/development/Host.h").display()
        )
    } else {
        bridge.into()
    };
    if ctx.own.packages.calls {
        bridge.push_str(native_views::calls::HEADER);
        if ctx.ibex_carrier {
            bridge.push_str(native_views::calls::WORKER);
            sources.retain(|p| !p.ends_with("apple/swift/IbexCarrier.swift"));
            sources.push(root().join("apple/native-views/ModuleCarrier.swift"));
        }
    }
    if ctx.resident.is_some_and(|(_, _, kind)| kind.calls()) {
        sources.push(root().join("apple/development/AppCalls.swift"));
        bridge += &format!(
            "#include \"{}\"\n",
            root().join("apple/development/AppCalls.h").display()
        );
    }
    if ctx.canvas {
        bridge += "#include \"Canvas.h\"\n";
        bridge += &canvas::header();
        if ctx.canvas_images {
            bridge += "bool exact_canvas_waiting_on_mount(const void *);\n";
            bridge += "bool exact_canvas_image_sizes(void *, const void *, const ExactSceneNaturalImageSize *, size_t, const uint8_t *, size_t);\n";
        }
        sources.extend(
            ["CanvasPublication", "CanvasView", "ResidentCanvas"]
                .map(|name| root().join(format!("apple/canvas/swift/{name}.swift"))),
        );
    }
    world::attach(
        &root(),
        ctx.app_worlds,
        ctx.selected_inputs.is_some(),
        ctx.two_contacts,
        &mut bridge,
        &mut sources,
    );
    sdui::attach(&root(), ctx.sdui, &mut bridge, &mut sources);
    fs::write(ctx.out.join("Bridge.h"), bridge).map_err(|e| e.to_string())?;
    let names = ctx
        .names
        .with_resolved_module(|name| ctx.own.packages.has_module(name));
    let driver = ["--sdk", ctx.sdk_name, "swiftc"];
    let target = ["-sdk", ctx.sdk, "-target", ctx.triple];
    let mut args = strings(&driver);
    args.extend(strings(&[
        "-parse-as-library",
        SWIFT_OPTIMIZATION,
        "-whole-module-optimization",
        "-swift-version",
        "5",
        "-module-name",
        &names.module,
    ]));
    args.extend(strings(&target));
    args.push("-import-objc-header".into());
    args.push(ctx.out.join("Bridge.h").display().to_string());
    let separate = (development || ctx.own.module_host)
        && !ctx.compile_only
        && !ctx.sdui
        && ctx.resident.is_none()
        && ctx.canvas_product.is_none()
        && ctx.own.packages.can_reuse_host();
    source_paths(&mut args, ctx.out, ctx.sdk);
    let mut link = Vec::new();
    if separate {
        link.extend(strings(&driver));
        link.extend(strings(&target));
        paths::link_paths(&mut link);
    } else {
        paths::link_paths(&mut args);
        if simulator && ctx.own.is_core() && !ctx.compile_only {
            args.extend(native_views::reuse::cache_flags(ctx.out)?);
        }
    }
    if ctx.clipboard_writer {
        super::clipboard::attach(
            ctx.out,
            ctx.sdk,
            ctx.triple,
            ctx.swift_cache_root,
            &mut args,
            separate.then_some(&mut link),
        )?;
    }
    if ctx.own.background_tasks {
        sources.push(root().join("apple/background/BackgroundHost.swift"));
        super::swift_hooks::background::attach(
            ctx.out,
            ctx.sdk,
            ctx.triple,
            ctx.swift_cache_root,
            ctx.clipboard_writer,
            &mut args,
            separate.then_some(&mut link),
        )?;
    }
    let package_build = native_views::local::Build {
        out: ctx.out,
        cache: ctx.swift_cache_root,
        resources: ctx.bundle,
        sdk: ctx.sdk,
        sdk_name: ctx.sdk_name,
        triple: ctx.triple,
        has_exact_modules: ctx.clipboard_writer || ctx.own.background_tasks,
    };
    if separate {
        link.extend(
            ctx.own
                .packages
                .attach_development(&package_build, &mut sources)?,
        );
    } else {
        args.extend(ctx.own.packages.attach(&package_build, &mut sources)?);
    }
    for directory in [ctx.out.to_path_buf(), root().join("apple/include")] {
        args.extend(["-I".into(), directory.display().to_string()]);
    }
    let ordinary_resident = ctx.resident.filter(|(_, _, kind)| !kind.draws());
    if let Some((_, _, kind)) = ordinary_resident {
        args.extend(prebuilt::Recipe::new(kind).ordinary_swift_flags());
    }
    if let Some(canvas) = ctx.canvas_product {
        args.extend(canvas.swift_input_flags());
        if simulator && canvas.fixture {
            args.extend(strings(&["-D", "CANVAS_ACCEPTANCE"]));
            sources.push(root().join("apple/tool/tests/canvas/ResidentPixels.swift"));
        }
        args.extend(strings(&["-D", "CANVAS"]));
        if development {
            args.extend(strings(&["-D", "CANVAS_DEVELOPMENT"]));
        }
    }
    if ctx.images && ordinary_resident.is_none() {
        args.extend(strings(SWIFT_IMAGES));
    }
    if ctx.vectors || ctx.sdui {
        if ctx.vectors && ordinary_resident.is_none() {
            args.extend(strings(SWIFT_VECTORS));
        }
        let archive = vectors::swift(
            ctx.out,
            ctx.sdk,
            ctx.triple,
            development,
            ctx.swift_cache_root,
            separate.then_some(&mut args),
        )?;
        if !ctx.compile_only {
            let linker = if separate { &mut link } else { &mut args };
            linker.push(archive.display().to_string());
        }
        args.extend(["-I".into(), ctx.out.display().to_string()]);
    }
    if ctx.native_hints && ordinary_resident.is_none() {
        args.extend(strings(SWIFT_NATIVE_HINTS));
    }
    if ctx.scene_admission && ordinary_resident.is_none() {
        args.extend(strings(SWIFT_SCENE_ADMISSION));
    }
    if ctx.field_change && ordinary_resident.is_none() {
        args.extend(strings(&["-D", "FIELD_CHANGE"]));
    }
    if !development {
        args.extend(strings(&["-Xfrontend", "-disable-reflection-metadata"]));
        if !ctx.compile_only {
            args.extend(strings(&["-Xlinker", "-no_function_starts"]));
        }
    }
    if let Some((_, _, kind)) = ctx.resident.filter(|(_, _, kind)| kind.draws()) {
        args.extend(
            ctx.canvas_product
                .expect("resident Canvas product")
                .resident_swift_defines(kind),
        );
    } else if ordinary_resident.is_none() {
        for (needed, flag) in [
            (ctx.scroll, "SCROLL"),
            (ctx.accessibility_hidden, "ACCESSIBILITY_HIDDEN"),
            (ctx.reports, "REPORTS"),
            (ctx.image_reports, "IMAGE_REPORTS"),
            (ctx.clock, "CLOCK"),
            (
                sources.iter().any(|p| p.ends_with("TransportHost.swift")),
                "TRANSPORT",
            ),
            (ctx.heading, "HEADING"),
            (ctx.button, "BUTTON"),
            (ctx.select_control, "SELECT_CONTROL"),
            (ctx.field, "FIELD"),
            (ctx.field_policy, "FIELD_POLICY"),
            (ctx.field_input, "FIELD_INPUT"),
            (ctx.field_keys, "FIELD_KEYS"),
            (ctx.hover, "HOVER"),
            (ctx.appearance, "APPEARANCE"),
            (ctx.box_paint, "BOX_PAINT"),
            (ctx.text_styles, "TEXT_STYLES"),
            (ctx.typography, "TYPOGRAPHY"),
            (ctx.native_hints, "NATIVE_HINTS"),
            (ctx.alerts, "ALERTS"),
            (ctx.dialog_commands, "DIALOG_COMMANDS"),
            (ctx.back_guards, "BACK_GUARDS"),
            (ctx.prompt_fields, "PROMPT_FIELDS"),
            (ctx.visual_effects, "VISUAL_STYLE"),
            (ctx.snap, "SNAP"),
            (ctx.nav_chrome, "NAV_CHROME"),
            (ctx.hrefs, "HREFS"),
            (ctx.viewport, "VIEWPORT"),
            // This flag links didMoveToWindow even without navigation or a canvas.
            (
                ctx.document_head || ctx.own.wakelock || ctx.own.orientationlock,
                "DOCUMENT_HEAD",
            ),
            (ctx.landmarks, "LANDMARKS"),
            (ctx.status_announcements, "STATUS_ANNOUNCEMENTS"),
            (ctx.authored_inert, "AUTHORED_INERT"),
            (ctx.colour_scopes, "COLOUR_SCOPES"),
            (development && ctx.app == "apple-tabs", "TABS_ACCEPTANCE"),
            (ctx.images, "IMAGES"),
            (ctx.image_control_hit, "IMAGE_CONTROL_HIT"),
            (ctx.vectors, "VECTORS"),
            (
                ctx.vectors && development && ctx.app.starts_with("apple-vectors"),
                "VECTOR_ACCEPTANCE",
            ),
            (ctx.accessibility, "ACCESSIBILITY"),
            (ctx.test_identifiers, "TEST_IDENTIFIERS"),
            (
                ctx.probe.is_some_and(|p| p.name == "counted"),
                "ORIGIN_ROW_REUSE",
            ),
            (ctx.navigation, "NAVIGATION"),
            (ctx.routed_paint, "ROUTED_PAINT"),
            (ctx.app == "notes", "NOTES"),
            (reference, "REFERENCE"),
            (development, "DEVELOPMENT"),
        ] {
            if needed {
                args.extend(strings(&["-D", flag]));
            }
        }
    }
    if ordinary_resident.is_none() && ctx.has_acceptance {
        args.extend(strings(&["-D", "ACCEPTANCE"]));
    }
    if let Some(selected) = ctx
        .selected_inputs
        .filter(|_| ordinary_resident.is_none() && ctx.origin.is_none())
    {
        args.extend(strings(&["-D", "CAPTURED_SESSION"]));
        if selected.clock {
            args.extend(strings(&["-D", "CAPTURED_CLOCK"]));
        }
        if selected.shown {
            args.extend(strings(&["-D", "CAPTURED_SHOWN"]));
        }
    }
    if ctx.observed || ctx.notes_checks {
        sources.push(root().join("apple/swift/Observation.swift"));
    }
    if simulator && !ctx.own.module_host {
        if ctx.nested_paging_fixture {
            sources.extend(
                ["Witness.swift", "PlacementWitness.swift"]
                    .map(|file| root().join("apple/tool/tests/nested_paging").join(file)),
            );
        }
        if ctx.app == "scene-admission" || (ctx.canvas && development) {
            sources.push(root().join("apple/tool/tests/scene_admission/ScrollGeometry.swift"));
        }
        if ctx.scene_admission_acceptance {
            sources.push(root().join("apple/tool/tests/scene_admission/Read.swift"));
        }
        if ctx.dialog_access_fixture {
            sources.push(root().join("apple/tool/tests/dialog_access/Witness.swift"));
        }
        if ctx.navigation && ctx.resident.is_none() {
            let walk = root().join("apple/tool/tests/navigation");
            sources.extend([walk.join("Walk.swift"), walk.join("WalkFieldReturn.swift")]);
        }
        if ctx.nav_pop_acceptance {
            args.extend(strings(&["-D", "NAV_POP_ACCEPTANCE"]));
        }
        if ctx.native_callback_acceptance {
            sources.push(root().join("apple/tool/tests/navigation/NativeCallbacks.swift"));
            args.extend(strings(&["-D", "NATIVE_CALLBACK_ACCEPTANCE"]));
        }
    }
    if ctx.observed {
        if !reference {
            sources.push(root().join("apple/swift/AppliedTree.swift"));
        }
        args.extend(strings(SWIFT_OBSERVATION));
    }
    ctx.own.mark(&mut sources);
    if ctx.observed || ctx.notes_checks || ctx.launch_marks {
        let clock =
            prebuilt::compile_clock_object(ctx.sdk_name, ctx.triple, ctx.sdk, ctx.out, separate)?;
        if !ctx.compile_only {
            let inputs = if separate { &mut link } else { &mut args };
            inputs.push(clock.display().to_string());
        }
    }
    prebuilt::status_observation(simulator, ctx.app, ctx.app_dir, &mut sources, &mut args);
    seed_patches::stage_development_sources(development, &mut sources, ctx.out)?;
    if separate {
        let (swift, libraries): (Vec<_>, Vec<_>) = sources
            .into_iter()
            .partition(|p| p.extension().is_some_and(|ext| ext == "swift"));
        let object = native_views::reuse::host_object(ctx.out, &args, &swift)?;
        link.push(object.display().to_string());
        link.extend(libraries.iter().map(|p| p.display().to_string()));
        args = link;
    } else {
        args.extend(
            sources
                .iter()
                .filter(|path| {
                    !ctx.compile_only || path.extension().is_none_or(|extension| extension != "a")
                })
                .map(|path| path.display().to_string()),
        );
    }
    let piece = select_piece(ctx);
    if ctx.compile_only && !reference {
        captured_inputs::check_clock(ctx.clock, ctx.selected_inputs, piece, &args)?;
    }
    if ctx.compile_only {
        args.extend(strings(&["-emit-object", "-o"]));
        args.push(ctx.out.join("ExactHello.o").display().to_string());
        run_swift(&args, ctx.swift_cache_root)?;
        return Ok(None);
    }
    link_and_finalize(ctx, &package_build, piece, &names, args, action)
}

fn dsym_path(executable: &Path) -> PathBuf {
    let mut path = executable.as_os_str().to_os_string();
    path.push(".dSYM");
    PathBuf::from(path)
}

fn select_piece(ctx: &SwiftLinkInputs<'_>) -> &'static str {
    if ctx.image_reports {
        "image_reports"
    } else if ctx.vectors && ctx.clock && !ctx.own.is_core() {
        "vectors"
    } else if ctx.companion {
        if ctx.clock {
            "images"
        } else {
            "images_shown"
        }
    } else if ctx.input_catalogue {
        if !ctx.clock {
            "shown"
        } else if ctx.typography
            && !ctx.native_hints
            && !(ctx.own.is_core() || ctx.own.is_dynamic_core())
        {
            "images"
        } else {
            "inputs"
        }
    } else if ctx.request_catalogue {
        "transport"
    } else {
        "session"
    }
}

fn link_and_finalize(
    ctx: &SwiftLinkInputs<'_>,
    package_build: &native_views::local::Build<'_>,
    piece: &str,
    names: &publication::ProductNames,
    mut args: Vec<String>,
    action: BuildAction<'_>,
) -> Result<Option<Product>> {
    let Options {
        simulator,
        development,
        reference,
    } = ctx.options;
    if let Some(canvas) = ctx.canvas_product {
        args.push(canvas.archive.display().to_string());
    } else if ctx.resident.is_some() {
        let BuildAction::RecordSwift {
            archive: Some(archive),
            ..
        } = &action
        else {
            return Err(
                "resident link needs its private archive; prepare the resident host".into(),
            );
        };
        args.push(archive.display().to_string());
    } else if !reference {
        let target = catalogue::target(simulator);
        let catalogue = swift_hooks::scene_catalogue(
            ctx.vectors,
            ctx.scene_admission,
            ctx.native_hints,
            ctx.typography,
            ctx.images,
        );
        let archive = if let Some(session) = ctx.session_archive {
            session.build(target, &catalogue, piece)?
        } else if let Some(origin) = ctx.origin {
            if !ctx.app_worlds.is_empty() {
                return Err("worlds cannot combine with an origin archive".into());
            }
            let archive = origin_product::product_archive(
                ctx.out,
                target,
                &catalogue,
                piece,
                (ctx.probe.is_some(), origin, ctx.clock),
                ctx.delivery_json.is_some(),
            )?;
            origin_product::link(&mut args, (ctx.bundle, ctx.identifier, simulator), origin)?;
            archive
        } else {
            ctx.own.archive(
                ctx.out,
                ctx.options,
                ctx.archive_root,
                (&catalogue, target, piece),
                ctx.clipboard_writer || ctx.test_identifiers || ctx.text_styles || ctx.navigation,
            )?
        };
        if let BuildAction::ModuleHost(dir) = action {
            module_pack::export(ctx.out, &archive, dir)?;
            return Ok(None);
        }
        if !archive.is_file() {
            return Err(Failure::environment(format!(
                "missing archive for {target}; run exact-apple-tool prebuild {}",
                ctx.platform
            )));
        }
        args.push(archive.display().to_string());
        if ctx.unused {
            args.extend(
                [
                    transport::archive(ctx.out, ctx.sdk, ctx.triple, development)?,
                    archive.with_file_name("libexact_apple_transport.a"),
                ]
                .iter()
                .map(|p| p.display().to_string()),
            );
        }
    }
    // The deferred registry entry is private to standalone app construction.
    if !reference && ctx.resident.is_none() {
        for argument in ["-unexported_symbol", "_exact_links_create_deferred"] {
            args.extend(strings(&["-Xlinker", argument]));
        }
    }
    args.extend(strings(SWIFT_FRAMEWORKS));
    if ctx.video || ctx.own.audio {
        args.extend(strings(&[
            "-framework",
            "AVFoundation",
            "-framework",
            "CoreMedia",
        ]));
    }
    if ctx.custom_fonts && !ctx.own.is_tier2() {
        args.extend(strings(&["-framework", "CoreText"]));
    }
    ctx.own.link_frameworks(ctx.canvas, !reference, &mut args);
    delivery::link(&mut args, ctx.delivery_json.is_some(), simulator)?;
    account_origin::link(&mut args, ctx.auth.is_some(), ctx.origin, simulator)?;
    let entitlements = entitle_simulator_app_modules(
        &mut args,
        ctx.bundle,
        ctx.identifier,
        simulator,
        &ctx.own.packages,
        ctx.origin.is_some_and(|origin| origin.account.is_some()),
    )?;
    world::link_if_selected(
        &root(),
        ctx.app_dir,
        ctx.app_worlds,
        simulator,
        ctx.out,
        &mut args,
    )?;
    sdui::link_if_selected(&root(), ctx.sdui, simulator, ctx.out, &mut args)?;
    args.push("-liconv".into());
    // LLP 1177.013: re-read on a new OS/device; withdraw below 15 ms paired saving,
    // above 5% unexplained first-commit image growth, or on changed byte/memory cost.
    // Other Apple platforms get no argument: the reading is an iPhone's.
    // Simulator dyld_sim lacks the hardware shared-cache layout LLP 1177.013 measured and
    // spends ~1.3-1.9s walking SafariServices' transitive closure on every launch (P9).
    if !simulator && ctx.launch_link {
        for argument in ["-needed_framework", "SafariServices"] {
            args.extend(strings(&["-Xlinker", argument]));
        }
    }
    if simulator && ctx.navigation && ctx.field && ctx.resident.is_none() {
        // The simulator field observer needs a generic stub for its optional delegate call.
        // Small selector stubs share that stub's binding.
        args.extend(strings(&["-Xlinker", "-objc_stubs_small"]));
    }
    // Preserve line tables before the device executable is stripped (LLP 1265.000 D1).
    let symbols_out = std::env::var_os("EXACT_DEVICE_DSYM").filter(|_| !simulator && !development);
    if symbols_out.is_some() {
        args.push("-gline-tables-only".into());
    }
    // The linker's default UUID hashes the output, so it keeps the bytes reproducible;
    // dyld refuses to launch an executable without LC_UUID, on a phone and in the simulator.
    let staged_order_file =
        crate::order_file::append_link_tail(ctx.out, ctx.executable, &mut args)?;
    #[cfg(test)]
    if let BuildAction::OriginLinkSeed { edit, .. } = &action {
        edit(&mut args)?;
    }
    world::link_swift_product(
        &mut args,
        ctx.out,
        ctx.executable,
        !ctx.app_worlds.is_empty(),
    )?;
    entitlements.remove()?;
    if let Some(path) = symbols_out {
        fs::rename(dsym_path(ctx.executable), path)
            .map_err(|e| format!("preserve device dSYM: {e}"))?;
    }
    if let Some(staged) = staged_order_file {
        staged.verify_link_map(&ctx.out.join("link.map"))?;
    }
    if let BuildAction::RecordSwift { selection, .. } = action {
        *selection = prebuilt::swift_flag_selection(&args);
    }
    let symbols = run(
        "xcrun",
        &["nm".into(), ctx.executable.display().to_string()],
    )?;
    fs::write(ctx.out.join("symbols.txt"), &symbols).map_err(|e| e.to_string())?;
    let binary = fs::read(ctx.executable).map_err(|e| e.to_string())?;
    let index = crate::selection::SymbolIndex::parse(&symbols)?;
    let image_roots = index.image_roots();
    if !ctx.images && !ctx.vectors && !image_roots.is_empty() {
        return Err(format!("an app without images reaches {image_roots:?}; select the image catalogue and Swift sources by use").into());
    }
    let video_roots = index.matching(&["SceneVideoView", "AVQueuePlayer", "AVPlayerLooper"]);
    let select_roots = index.matching(&["SceneSelect"]);
    if !ctx.select_control && !select_roots.is_empty() {
        return Err(format!(
            "an app without <select> reaches {select_roots:?}; select Select.swift only by use"
        )
        .into());
    }
    if !ctx.slider && index.has_root("SceneSlider") {
        return Err("an app without a range control links Slider.swift".into());
    }
    if !ctx.switch_control && index.has_root("SceneSwitch") {
        return Err(
            "an app without a switch reaches SceneSwitch; select Switch.swift only by use".into(),
        );
    }
    if !ctx.file_picker && index.has_root("SceneFilePicker") {
        return Err("an app without file inputs reaches SceneFilePicker".into());
    }
    if !ctx.date_picker.day && index.has_root("SceneDatePicker") {
        return Err("an app without date inputs reaches SceneDatePicker".into());
    }
    if !ctx.date_picker.time && index.has_root("SceneTimePicker") {
        return Err("an app without time inputs reaches SceneTimePicker".into());
    }
    if symbols.contains("SceneAudioView") != ctx.own.audio {
        return Err("SceneAudioView must link exactly when the plan declares audio".into());
    }
    if !ctx.video && !video_roots.is_empty() {
        return Err(format!("an app without video reaches {video_roots:?}; select VideoView.swift and AVFoundation only by use").into());
    }
    let native_view_roots = index.matching(&["NativeViewHost", "SceneNativeViewContainer"]);
    if !ctx.native_views && !native_view_roots.is_empty() {
        return Err(format!("an app without native views reaches {native_view_roots:?}; select NativeViewHost.swift only by use").into());
    }
    let material_roots = index.matching(&["GlassHost", "UIGlassEffect", "UIGlassContainerEffect"]);
    if !ctx.material && !material_roots.is_empty() {
        return Err(format!("an app without glass/materials reaches {material_roots:?}; select GlassHost.swift only by use").into());
    }
    let shadow_roots = index.matching(&["BoxShadowHost"]);
    if !ctx.box_shadow && !shadow_roots.is_empty() {
        return Err(format!("an app without box-shadow reaches {shadow_roots:?}; select BoxShadowHost.swift only by use").into());
    }
    let transform_roots = index.matching(&["TransformHost"]);
    if !ctx.transform && !transform_roots.is_empty() {
        return Err(format!("an app without box transforms reaches {transform_roots:?}; select TransformHost.swift only by use").into());
    }
    let scroll_edge_roots = index.matching(&["ScrollEdgeHost"]);
    if !ctx.scroll_edge && !scroll_edge_roots.is_empty() {
        return Err(format!("an app without scroll-edge effects reaches {scroll_edge_roots:?}; select ScrollEdgeHost.swift only by use").into());
    }
    let refresh_roots = index.matching(&["RefreshHost", "UIRefreshControl"]);
    if !ctx.refresh && !refresh_roots.is_empty() {
        return Err(format!(
            "an app without pull-to-refresh reaches {refresh_roots:?}; select RefreshHost.swift only by use"
        )
        .into());
    }
    let motion_roots = index.matching(&["MotionHost", "MotionPose", "MotionWire"]);
    if !ctx.motion && !motion_roots.is_empty() {
        return Err(format!("an app without press feedback or keyframe animations reaches {motion_roots:?}; select MotionHost.swift, MotionKeyframes.swift, and MotionWire.swift only by use").into());
    }
    let tab_bar_roots = index.matching(&["TabBarHost", "UITabAccessory"]);
    if !ctx.native_tab_bar && !tab_bar_roots.is_empty() {
        return Err(format!("an app without native tab bar reaches {tab_bar_roots:?}; select TabBarHost.swift only by use").into());
    }
    let font_roots = index.matching(&["CustomFontsHost", "CTFontManagerRegisterFontsForURL"]);
    if !ctx.custom_fonts && !font_roots.is_empty() {
        return Err(format!(
            "an app without custom fonts reaches {font_roots:?}; select FontsHost.swift only by use"
        )
        .into());
    }
    let keyboard_roots = index.matching(&["KeyboardHost"]);
    if !ctx.keyboard_host && !keyboard_roots.is_empty() {
        return Err(format!("an app without keyboard resize reaches {keyboard_roots:?}; select KeyboardHost.swift only by use").into());
    }
    if !ctx.image_load && index.has_root("ImageLoadHost") {
        return Err(
            "an app without <image load=...> reaches ImageLoadHost; select ImageLoad.swift only by use"
                .into(),
        );
    }
    let sites_symbol = ctx.selected_inputs.map_or_else(
        || "exact_session_development_sites".to_owned(),
        |selected| format!("{}development_sites", selected.prefix()),
    );
    publication::verify_executable_markers(
        &index,
        &binary,
        publication::MarkerExpectations {
            flavor: ctx.flavor,
            platform: ctx.platform,
            development,
            reference,
            resident: ctx.resident.is_some(),
            launch_marks: ctx.launch_marks,
            notes_checks: ctx.notes_checks,
            observed: ctx.observed,
            own_observed: ctx.own.observed(),
            admits_canvas: !reference && (ctx.canvas || !ctx.app_worlds.is_empty()),
            sites_symbol: sites_symbol.as_str(),
        },
    )?;
    let mut opts = publication::plist_options(
        ctx.identifier,
        &names.product,
        ctx.images,
        !ctx.app_worlds.is_empty(),
        ctx.multiple_scenes,
        ctx.app_fonts.to_vec(),
        ctx.manifest,
    )?;
    names.apply(&mut opts);
    opts.minimum_os = ctx.minimum_os.to_owned();
    opts.usage_descriptions
        .extend(ctx.own.packages.purposes.clone());
    opts.authentication_schemes = ctx.own.packages.callbacks.iter().cloned().collect();
    for scheme in ctx.own.packages.url_schemes() {
        opts.add_url_scheme(&scheme);
    }
    // The store archive compiles its own --icon before copying the linked files.
    let archive_icon =
        !simulator && std::env::var("EXACT_DEVICE_ICON_OWNER").as_deref() == Ok("xcode");
    if !ctx.shared_host && !archive_icon {
        module_pack::compile_icon(ctx.manifest, ctx.app_dir, package_build, &mut opts)?;
    }
    let plist = ctx
        .own
        .named(exact_apple_stamp::plist::render_info_plist(&opts));
    Ok(Some(publication::finalize_bundle(
        ctx.out,
        ctx.bundle.to_path_buf(),
        ctx.executable.to_path_buf(),
        ctx.identifier.to_owned(),
        &plist,
        simulator,
    )?))
}

const KEYCHAIN_ENTITLEMENT_FILES: [&str; 2] =
    ["Keychain.entitlements", "Keychain.entitlements.der"];

/// Temporary Simulator Keychain entitlement files written beside a bundle during linking.
#[must_use]
pub(super) struct SimulatorEntitlements {
    dir: Option<PathBuf>,
}

impl SimulatorEntitlements {
    /// Remove the temporary entitlement files after linking succeeds.
    pub(super) fn remove(mut self) -> Result<()> {
        if let Some(dir) = self.dir.take() {
            for file in KEYCHAIN_ENTITLEMENT_FILES {
                let path = dir.join(file);
                fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
        Ok(())
    }
}

impl Drop for SimulatorEntitlements {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.take() {
            for file in KEYCHAIN_ENTITLEMENT_FILES {
                let _ = fs::remove_file(dir.join(file));
            }
        }
    }
}

/// Whether a Simulator link for `packages` needs Keychain entitlements embedded.
pub(super) fn needs_simulator_keychain_entitlements(
    simulator: bool,
    packages: &native_views::local::Packages,
    has_account_origin: bool,
) -> bool {
    simulator && (packages.views || packages.calls) && !has_account_origin
}

/// Embed Simulator Keychain entitlements when linking app-owned Swift calls or views
/// (`LLP 1024`, `LLP 1172.008.003`) without an `origin.account` product so `SecItem*`
/// calls succeed on Simulator.
pub(super) fn entitle_simulator_app_modules(
    args: &mut Vec<String>,
    bundle: &Path,
    identifier: &str,
    simulator: bool,
    packages: &native_views::local::Packages,
    has_account_origin: bool,
) -> Result<SimulatorEntitlements> {
    if needs_simulator_keychain_entitlements(simulator, packages, has_account_origin) {
        account_origin::entitle(args, bundle, identifier)?;
        let dir = bundle
            .parent()
            .ok_or("the bundle has no product directory")?
            .to_path_buf();
        return Ok(SimulatorEntitlements { dir: Some(dir) });
    }
    Ok(SimulatorEntitlements { dir: None })
}

#[cfg(test)]
#[path = "swift_link_tests.rs"]
mod tests;

impl CapturedInputs {
    pub fn prefix(self) -> &'static str {
        "exact_clock_shown_"
    }

    pub fn image_prefix(self) -> &'static str {
        "exact_images_clock_shown_"
    }
}
