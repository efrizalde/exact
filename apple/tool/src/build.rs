use crate::{artifact, ledger, root, run, run_swift, sdk_tool, strings, Failure, Result};
use exact_op::Outcome;
use prebuilt::ResidentKind;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub simulator: bool,
    pub development: bool,
    pub reference: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Product {
    pub bundle: PathBuf,
    pub executable: PathBuf,
    pub identifier: String,
    pub executable_bytes: u64,
    pub bundle_bytes: u64,
    pub ledger: BTreeMap<String, u64>,
}

pub fn prebuild(simulator: bool) -> Result<()> {
    prepare_catalogue(simulator).map(drop)
}

pub(crate) use catalogue::prepare as prepare_catalogue;
pub use catalogue::{prepare_host as prebuild_host, HostInputs};
pub use exact_apple_stamp::plist::xml_escape;
pub use session_archive::prebuild_ibex_carrier;
#[cfg(test)]
mod tier2_plan_check;
#[cfg(test)]
pub(crate) use tier2_plan_check::core_product_tier2_plan_check;

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
pub(crate) use catalogue::device_cargo;
#[cfg(target_os = "macos")]
pub use catalogue::inputs::build_environment;
pub fn prebuild_resident() -> Result<()> {
    prebuilt::prepare(|_| Ok(())).map(|_| ())
}

include!("build/archive_recipes.rs");

pub mod account_origin;
mod ahap;
mod auth;
mod canvas;
pub mod clipboard;
pub mod delivery;
pub(crate) mod haptics;
mod motion;
pub mod native_views;
mod sdui;
mod world;
mod world_target;
pub use canvas::typecheck_caltrain_canvas_inputs;
pub use world::{link_swift_product, world_surface_selector};
pub use world_target::{build_target_world_archive, build_target_world_archive_with_options};
pub(crate) mod button_metrics;
mod captured_inputs;
pub use captured_inputs::{CapturedInputs, LinkSelection};
#[cfg_attr(not(unix), path = "build/catalogue_remote.rs")]
mod catalogue;
mod core_product;
pub mod mac_store;
pub use core_product::{
    build_app_core, build_app_core_from, build_app_core_seed, build_core, build_core_seed,
    build_dev_device, build_observed_pair, build_simulator_app, build_target_core_archive,
    build_target_dynamic_core_archive, build_tier2, core_archive_recipe, link_wall_clock,
    CoreArchivePlan,
};
pub mod dev_host;
pub(crate) mod images;
pub mod module_pack;
pub use images::{plan_uses_image_load, ImageEvents};
mod origin;
pub use origin::{admit_ios_collection, collection_declaration_range, fixed_answers};
mod list_placement;
mod origin_product;
pub use origin_product::{
    build as build_origin_product, build_probe as build_origin_probe, build_target_origin_archive,
    build_target_origin_archive_with_options, identifiers as origin_identifiers,
    origin_session_links,
};
mod app_bytecode;
mod products;
pub(crate) use products::build_preparing;
use products::{app_product, app_product_at};
pub use products::{
    build, build_app, build_app_from, build_image_field_probe, build_resident, build_resident_from,
    compile_app, compile_app_from, product_directory,
};
mod paths;
use paths::{list_fixtures, source_paths};
pub mod prebuilt;
mod publication;
mod scene_headers;
mod session_archive;
use session_archive::SessionArchive;
pub(crate) mod sharing;
mod swift_hooks;
mod swift_link;
pub use paths::{build_scroll_only_automation_seed, catalogue_archive, fold_sdk_source};
pub use publication::{build_app_with_launch_audit, outcome};
use publication::{directory_bytes, launch_link, worlds};
#[cfg(test)]
use publication::{plist, plist_for_world};
pub use scene_headers::scene_headers;
pub use swift_hooks::window_hooks::{emit_fold_hooks, SCROLL_EDGE_HOOKS};
pub use swift_hooks::{
    emit_image_loader_hooks, emit_row_raster_list_links, scene_catalogue, TIER2_TEXT_C_HEADER,
    WORKER_ENGINE_C_HEADER,
};
pub mod resident;
pub mod seed_patches;
mod vectors;
pub mod wakelock;
const SWIFT_OPTIMIZATION: &str = "-Osize";
const SWIFT_FRAMEWORKS: &[&str] = &[
    "-framework",
    "UIKit",
    "-framework",
    "QuartzCore",
    "-framework",
    "Security",
];
const SWIFT_IMAGES: &[&str] = &["-Xcc", "-DIMAGES"];
const SWIFT_VECTORS: &[&str] = &["-Xcc", "-DVECTORS"];
const SWIFT_NATIVE_HINTS: &[&str] = &["-Xcc", "-DNATIVE_HINTS"];
const SWIFT_SCENE_ADMISSION: &[&str] = &["-Xcc", "-DSCENE_ADMISSION"];
const SWIFT_OBSERVATION: &[&str] = &["-D", "OBSERVATION"];
enum BuildAction<'a> {
    Compile,
    Link,
    LinkWithLaunchAudit(&'a Path),
    /// Link the product with a session archive of its own (LLP 1190 C8).
    LinkOwn(core_product::Own),
    LinkSimulatorApp,
    ModuleHost(&'a Path),
    /// Link that product again, with the host's launch mark compiled in.
    LinkObserved(core_product::Own),
    LinkOrigin,
    LinkOriginProbe(origin_product::Probe<'a>),
    #[cfg(test)]
    OriginLinkSeed {
        origin: bool,
        out: &'a Path,
        edit: &'a origin_product_tests::LinkEdit<'a>,
    },
    LinkImageFieldProbe,
    LinkScrollOnlyAutomationSeed,
    RecordSwift {
        selection: &'a mut String,
        archive: Option<&'a Path>,
    },
    PrepareAndLink(fn(bool) -> Result<PathBuf>),
}

fn build_at(
    options: Options,
    (app, source): (&str, &Path),
    transport: bool,
    unused: bool,
    resident: Option<(&str, &Path, ResidentKind)>,
    action: BuildAction<'_>,
    selected_canvas: Option<&canvas::CanvasProduct>,
) -> Result<Option<Product>> {
    let compile_only = matches!(action, BuildAction::Compile);
    let mut own = core_product::Selected::for_build(&action, options.development);
    let probe = match action {
        BuildAction::LinkOriginProbe(source) => Some(source),
        _ => None,
    };
    let qualify_origin = matches!(action, BuildAction::LinkOrigin) || probe.is_some();
    #[cfg(test)]
    let qualify_origin =
        qualify_origin || matches!(action, BuildAction::OriginLinkSeed { origin: true, .. });
    let unpublished = compile_only || options.reference;
    let app_dir = match source.parent() {
        Some(dir) if dir.as_os_str().is_empty() => Path::new("."),
        Some(dir) => dir,
        None => return Err("app source needs a parent directory".into()),
    };
    let manifest = contract::Manifest::read(app_dir).map_err(Failure::check)?;
    let manifest_id = publication::manifest_id(&action, &manifest)?;
    let launch_link = launch_link(&manifest.json)?;
    let app_worlds = worlds(&manifest.json)?;
    let default_world = app_worlds.keys().next().map_or("world", String::as_str);
    let contact_surfaces = world::contact_surfaces(&manifest.json, &app_worlds)?;
    let Options {
        simulator,
        development,
        reference,
    } = options;
    let (platform, sdk_name, _) = catalogue::names(simulator);
    let flavor = if development {
        "development"
    } else {
        "release"
    };
    let mut standalone_drawers = Vec::new();
    let mut origin = None;
    let mut haptics = haptics::Patterns::default();
    let mut app_bytecode = None;
    let compiled = if reference {
        None
    } else {
        let tool = "exact-apple-tool";
        let fix = ["cargo", "run", "-p", tool, "--", "build", platform];
        let target = match action {
            _ if resident.is_some() => origin::Target::Resident,
            BuildAction::ModuleHost(_)
            | BuildAction::LinkSimulatorApp
            | BuildAction::LinkOwn(core_product::Own::Core | core_product::Own::DynamicCore)
            | BuildAction::LinkObserved(core_product::Own::Core) => origin::Target::Core,
            _ => origin::Target::Standalone(app_dir, compile_only),
        };
        let (compiled, selected) =
            origin::compile_for_build(source, target, qualify_origin, |errors| {
                Failure::compilation_refusals(errors, &fix)
            })?;
        if qualify_origin && selected.is_none() {
            return Err("origin qualification requires a collection envelope".into());
        }

        haptics = haptics::Patterns::for_plan(app_dir, &manifest.json, &compiled.0)
            .map_err(|e| Failure::finding(e, &["exact", "check", "ios"]))?;
        origin = selected;
        let bytes = compiled.0.encode();
        app_bytecode = app_bytecode::resolve(
            app_dir,
            &compiled.0,
            &compiled.1,
            development,
            resident.is_some(),
            origin.is_some(),
        )
        .map_err(|why| Failure::finding(why, &fix))?;
        if !compile_only && resident.is_none() {
            publication::check_extensions(&manifest.json)?;
        }
        let has_world = !app_worlds.is_empty();
        if has_world && resident.is_some() {
            return Err("resident iOS sessions cannot mount declared worlds; build a standalone iOS app instead".into());
        }
        own.set_worlds(has_world);
        // Before the kind refusals: this one names each canvas and its surface.
        if selected_canvas.is_none() && !has_world {
            standalone_drawers = crate::selection::app_canvas(&compiled.0, app_dir, compile_only)?;
        }
        let has_canvas = selected_canvas.is_some() || !standalone_drawers.is_empty();
        if let Some((_, message)) = button_metrics::target_error(&compiled.0, &manifest) {
            return Err(Failure::finding(message, &fix));
        }
        own.select_app_providers(
            &compiled.0,
            &manifest.json,
            resident.is_none() && origin.is_none() && !has_canvas && !has_world,
        )
        .map_err(|message| Failure::finding(message, &fix))?;
        if !has_canvas && !has_world {
            crate::recorded_canvas::check_plan(&compiled.0)
                .map_err(|error| Failure::finding(error, &fix))?;
        }
        own.bar_menus = crate::admit::product_menus(&compiled.0)?;
        let mut refusals = crate::admit::product_refusals(&compiled.0, has_canvas, has_world);
        let tier2_promotions = if resident.is_none() && !reference {
            crate::selection::tier2_text_promotions(&compiled.0)
        } else {
            Vec::new()
        };
        if !tier2_promotions.is_empty() && !own.is_tier2() {
            if origin.is_some() || has_canvas {
                let kind = if origin.is_some() { "origin" } else { "Canvas" };
                refusals.push(format!(
                    "{} ({kind} products do not link Tier-2 text archives yet)",
                    crate::selection::format_tier2_promotion_diagnostic(&tier2_promotions)
                ));
            } else if own.promote_tier2() {
                eprintln!(
                    "exact-apple-tool: {}",
                    crate::selection::format_tier2_promotion_diagnostic(&tier2_promotions)
                );
            }
        }
        let styles =
            crate::selection::style_refusals_for_product(&compiled.0, own.is_tier2(), has_canvas);
        if !styles.is_empty() {
            let names: Vec<_> = styles
                .iter()
                .map(|(node, name)| format!("{name} on plan node {node}"))
                .collect();
            refusals.push(format!(
                "{}; remove those styles or add their scene and applier translation",
                names.join(", ")
            ));
        }
        if !refusals.is_empty() {
            return Err(Failure::finding(
                format!("UIKit cannot present {}", refusals.join(". ")),
                &fix,
            ));
        }
        if resident.is_none() {
            origin::admit_engine(&compiled.0, origin.as_ref()).map_err(|e| {
                Failure::finding(format!("iOS core engine cannot admit plan: {e}"), &fix)
            })?;
        }
        let vector_data = (!has_canvas
            && (resident.is_some() || exact_apple_stamp::vectors::needed(&compiled.0)))
        .then(|| exact_apple_stamp::vectors::bake(&compiled.0))
        .transpose()?;
        Some((compiled, bytes, vector_data))
    };
    let ibex_carrier = app_bytecode.is_some();
    let dedicated =
        own.is_some() || origin.is_some() || resident.is_some() || !standalone_drawers.is_empty();
    let session_archive = compiled
        .as_ref()
        .filter(|_| !dedicated)
        .and_then(|((plan, _), _, _)| SessionArchive::for_plan(plan, ibex_carrier));
    let archive_root = if unpublished || dedicated || session_archive.is_some() {
        root().join("target/skelios")
    } else if let BuildAction::PrepareAndLink(prebuild) = action {
        prebuild(simulator)?
    } else {
        catalogue::read(simulator)?
    };
    let app = if reference { "reference" } else { app };
    // The installed host has no simulator probe or its external clock object.
    let simulator_checks = simulator && !own.module_host;
    let observed = simulator_checks || own.observed();
    let appearance_acceptance = (development || simulator) && app == "apple-appearance";
    let accessibility_fixture =
        matches!(app, "product-tabs" | "hidden-row-access" | "inline-access");
    let notes_checks = development && app == "notes" && resident.is_none();
    let captured_input_checks = simulator
        && matches!(
            app,
            "apple-list-captured-inputs" | "apple-image-captured-inputs"
        )
        && resident.is_none();
    let list_checks = (app == "apple-list-captured-inputs"
        || (development || simulator) && matches!(app, "apple-list" | "apple-list-loopback"))
        && resident.is_none();
    let engine = if origin.is_some() {
        "-origin"
    } else {
        own.suffix()
    };
    let name = probe.map_or_else(
        || format!("{platform}-{app}{engine}-{flavor}"),
        |probe| format!("{platform}-{app}{engine}-{flavor}-probe-{}", probe.name),
    );
    let matrix = compile_only.then(|| product_directory("compile-only"));
    let out = resident
        .map(|(_, out, _)| out.to_path_buf())
        .or_else(|| matrix.as_ref().map(|root| root.join(&name)))
        .unwrap_or_else(|| product_directory(&name));
    #[cfg(test)]
    let out = match &action {
        BuildAction::OriginLinkSeed { out, .. } => out.to_path_buf(),
        _ => out,
    };
    let swift_cache_root = matrix.as_deref().unwrap_or(&out);
    let shared_host = resident.is_some() || reference || own.is_shared_host();
    let (names, bundle, executable) =
        publication::ProductNames::prepare(&out, &manifest, shared_host)?;
    let app_target = (resident.is_none() && !reference).then_some(&manifest);
    let (triple, minimum_os) = swift_link::deployment_target(simulator, app_target)?;
    let sdk = sdk_tool("xcrun", &strings(&["--sdk", sdk_name, "--show-sdk-path"]))?;
    let identifier = publication::identifier(
        manifest_id,
        (app, engine, flavor),
        resident.map(|(id, _, _)| id),
        probe.map(|p| p.name),
    );
    let (
        mut navigation,
        mut appearance,
        mut heading,
        mut button,
        mut field,
        mut scroll,
        mut reports,
        mut clock,
        mut text_styles,
        mut images,
        mut accessibility,
    ) = (
        false, false, false, false, false, false, false, false, false, false, false,
    );
    let (mut test_identifiers, mut accessibility_hidden, mut prompt_fields) = (false, false, false);
    let (mut vectors, mut delivery_json, mut sdui, mut auth) = (false, None, false, None);
    let mut hosts = swift_link::OptInHosts::default();
    let mut image_events = images::ImageEvents::default();
    let (mut field_policy, mut field_input, mut field_keys, mut hover) =
        (false, false, false, false);
    let mut field_change = false;
    let mut image_reports = false;
    let (mut box_paint, mut routed_paint) = (false, false);
    let dynamic_core = own.is_dynamic_core();
    let mut typography = resident.is_some() || dynamic_core;
    let mut input_catalogue = false;
    let mut request_catalogue = false;
    let mut selected_inputs = None;
    let (mut dialog_commands, mut back_guards) = (false, false);
    let mut native_hints = resident.is_some() || !standalone_drawers.is_empty();
    let mut document_head = resident.is_some();
    let mut landmarks = resident.is_some();
    let mut status_announcements = false;
    let mut authored_inert = false;
    let mut colour_scopes = resident.is_some();
    let mut image_control_hit = false;
    let mut scene_admission = resident.is_some();
    let mut alerts = resident.is_some();
    let mut visual_effects = resident.is_some();
    let mut snap = resident.is_some();
    let mut nav_chrome = resident.is_some();
    let mut hrefs = resident.is_some();
    let mut viewport = resident.is_some();
    let mut keyboard_host = false;
    let mut companion = false;
    let navigation_acceptance = simulator
        && (matches!(app, "apple-navigation" | "navigation-inset-work")
            || app.starts_with("navigation-late-scroll-"));
    let scene_admission_acceptance = simulator && app == "scene-admission";
    let nested_paging_fixture = simulator
        && matches!(
            app,
            "nested-paging" | "nested-paging-direct" | "nested-paging-placements"
        );
    let dialog_access_fixture =
        simulator && ["dialog-access", "sheet-access", "nested-sheet-access"].contains(&app);
    let nav_pop_acceptance = simulator && (app == "phase-urls" || app.starts_with("phase-urls-"));
    let native_callback_acceptance =
        simulator && (app == "native-callbacks" || app.starts_with("native-callbacks-"));
    let mut has_acceptance = false;
    let standalone_canvas = if standalone_drawers.is_empty() {
        None
    } else {
        let ((plan, _), _, _) = compiled.as_ref().expect("Canvas plan");
        Some(canvas::prepare(
            app_dir,
            &out,
            options,
            standalone_drawers,
            canvas::Host::Standalone { ibex_carrier },
            false,
            plan,
        )?)
    };
    let canvas_product = selected_canvas.or(standalone_canvas.as_ref());
    let canvas = canvas_product.is_some();
    let canvas_images = canvas_product.is_some_and(|product| product.images);
    let canvas_field_events = canvas_product.is_some_and(|product| product.field_events);
    if let Some(canvas) = canvas_product {
        fs::write(
            bundle.join("canvas-drawers.json"),
            serde_json::to_vec(&canvas.drawers).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
    }
    let mut sources = vec![root().join("apple/swift/App.swift")];
    let mut launch_marks = false;
    let mut multiple_scenes = false;
    let audit_launch = match action {
        BuildAction::LinkWithLaunchAudit(source) => Some(source),
        _ => None,
    };
    if let Some(((plan, map), bytes, vector_data)) = compiled {
        vectors = vector_data.is_some();
        sdui = crate::selection::sdui(&plan);
        if let Some(bytes) = vector_data {
            fs::write(bundle.join("vectors.bin"), bytes).map_err(|e| e.to_string())?;
            sources.push(root().join("apple/vectors/Host.swift"));
            if development && app.starts_with("apple-vectors") {
                sources.push(root().join("apple/tool/tests/vectors/Checks.swift"));
            }
        }
        images = canvas_images
            || !canvas && (resident.is_some() || crate::selection::native(&plan, "Image"));
        hosts = swift_link::select_opt_in_hosts(
            &plan,
            app_dir,
            canvas,
            resident.is_some(),
            dynamic_core,
            &mut sources,
            &mut own,
        )?;
        let swift_link::OptInHosts {
            video,
            native_views,
            select_control,
            file_picker,
            date_picker,
            slider,
            switch_control,
            material,
            box_shadow,
            transform,
            refresh,
            scroll_edge,
            native_tab_bar,
            custom_fonts,
            uses_transform,
            motion,
            ..
        } = hosts;
        own.file_picker = file_picker;
        own.bound_path = plan
            .nodes
            .iter()
            .enumerate()
            .any(|(i, _)| exact_vector::lower::has_bound_path(&plan, i as u32));
        own.date_picker = date_picker.any();
        image_control_hit =
            images && (resident.is_some() || crate::selection::image_control_hit(&plan));
        let reloadable = resident.is_some() || dynamic_core;
        image_events = images::ImageEvents::select(&plan, images, resident.is_some() && !canvas);
        accessibility = reloadable || crate::selection::accessibility(&plan);
        test_identifiers = reloadable || crate::selection::test_identifiers(&plan);
        visual_effects |= crate::selection::visual_effects(&plan);
        snap |= crate::selection::snap(&plan);
        if visual_effects {
            sources.push(root().join("apple/swift/NativeAppearance.swift"));
        }
        if snap {
            sources.push(root().join("apple/swift/Snap.swift"));
        }
        if appearance_acceptance {
            sources.push(root().join("apple/tool/tests/appearance/Checks.swift"));
        }
        document_head |= crate::selection::native(&plan, "Head");
        landmarks |= crate::selection::landmarks(&plan);
        colour_scopes |= crate::selection::colour_scopes(&plan);
        let scheme = exact_core_link::plan_uses_set_scheme(&plan);
        scene_admission = canvas || document_head || landmarks || colour_scopes || scheme;
        if colour_scopes {
            sources.push(root().join("apple/swift/ColourScopes.swift"));
        }
        if document_head {
            sources.push(root().join("apple/swift/Head.swift"));
        }
        hrefs |= crate::selection::hrefs(&plan);
        let mut owner = swift_hooks::owner_policy(&plan);
        owner.scroll_drag_start |= reloadable && !canvas && origin.is_none();
        owner.element_scroll = (owner.element_scroll || reloadable) && !canvas && origin.is_none();
        let fold_env = owner.enabled || resident.is_some() || crate::selection::fold_env(&plan);
        viewport |= crate::selection::viewport(&plan) || fold_env || owner.scroll_geometry;
        let search = reloadable || crate::selection::header_search(&plan);
        own.bar_menus |= reloadable;
        own.arrangement = owner.arrangement;
        nav_chrome |= own.bar_menus
            || search
            || crate::selection::navigation_chrome(&plan)
            || native_tab_bar
            || (owner.enabled && owner.routed);
        if hrefs {
            sources.push(root().join("apple/swift/Href.swift"));
        }
        if viewport {
            sources.push(root().join("apple/swift/Viewport.swift"));
        }
        if fold_env {
            sources.push(root().join("apple/swift/FoldHost.swift"));
            if crate::selection::viewport_preferences(&plan) {
                sources.push(root().join("apple/swift/ViewportPreferences.swift"));
            }
            sources.push(fold_sdk_source(&sdk)?);
        }
        if nav_chrome {
            sources.push(root().join("apple/swift/Chrome.swift"));
        }
        if development && app == "apple-tabs" {
            sources.push(root().join("apple/tool/tests/navigation/Tabs.swift"));
        }
        if navigation_acceptance {
            sources.push(root().join("apple/tool/tests/navigation/Checks.swift"));
            sources.push(root().join("apple/tool/tests/navigation/LateScroll.swift"));
        }
        companion = !canvas && !own.is_core() && (images || vectors);
        let dialogs =
            captured_inputs::DialogEntries::for_plan(&plan, canvas, resident.is_some(), companion);
        (dialog_commands, back_guards) =
            dialogs.map_or((false, false), |dialog| (dialog.commands, dialog.guards));
        alerts |= dialog_commands || crate::selection::alerts(&plan);
        accessibility |= alerts;
        if let Some((_, refusal)) = sharing::command_refusal(&plan, canvas, origin.is_some()) {
            return Err(refusal.into());
        }
        let captured = reloadable && !canvas && origin.is_none();
        let share = captured || sharing::uses_share(&plan);
        let open_url = captured || sharing::uses_open_url(&plan);
        let field_commands = reloadable || exact_core_link::plan_uses_field_commands(&plan);
        field = reloadable || crate::selection::native(&plan, "Field");
        keyboard_host = field || fold_env || native_views;
        let padded_fields = field && (reloadable || crate::selection::field_insets(&plan));
        let textarea = field && (reloadable || crate::selection::textarea(&plan));
        let growing_textarea =
            textarea && (reloadable || crate::selection::growing_textarea(&plan));
        let selection = textarea && (reloadable || crate::selection::textarea_selection(&plan));
        let areas = [textarea, growing_textarea, selection];
        captured_inputs::add_editor_sources(&mut sources, keyboard_host, padded_fields, areas);
        field_policy = reloadable || crate::selection::field_policy(&plan);
        let resident_submit = resident.is_some() && !canvas;
        let field_submit = resident_submit
            || canvas_product.map_or_else(
                || crate::selection::field_submit(&plan),
                |canvas| canvas.field_submit,
            );
        if let Some(canvas) = canvas_product {
            accessibility_hidden = canvas.accessibility_hidden;
            status_announcements = canvas.status_announcements;
            authored_inert = canvas.authored_inert;
            prompt_fields = canvas.prompt_fields;
            field_change = canvas.field_change;
            field_keys = canvas.field_keys;
            hover = canvas.hover;
        } else {
            accessibility_hidden = dynamic_core || crate::selection::accessibility_hidden(&plan);
            status_announcements = crate::selection::status_announcements(&plan);
            authored_inert = prebuilt::authored_inert(&plan);
            prompt_fields = alerts && field && crate::selection::prompt_fields(&plan);
            field_change = resident.is_some()
                || crate::selection::field_handles(&plan, exact_plan::EventKind::Change);
            field_keys = resident.is_some() || crate::selection::window_keys(&plan);
            hover = resident.is_some()
                || plan
                    .handlers
                    .iter()
                    .any(|handler| handler.event == exact_plan::EventKind::Hover);
        }
        field_input = reloadable
            || field_change
            || crate::selection::field_handles(&plan, exact_plan::EventKind::Input);
        let gestures = swift_hooks::needs_gesture_bridge(&plan);
        own.set_gestures(gestures);
        let layout_pan = exact_core_plan::presentation::hears_pan(&plan);
        let gesture_commits = swift_hooks::plan_uses_gesture_commits(&plan);
        let separator_keys = resident_submit || crate::selection::separator_keys(&plan);
        if separator_keys {
            sources.push(root().join("apple/swift/Separator.swift"));
        }
        let keys = field_keys || separator_keys;
        let media = video || own.audio;
        let input_controls = slider || switch_control || file_picker || date_picker.any();
        let native_interactions =
            alerts || hrefs || keys || hover || gesture_commits || search || refresh;
        captured_inputs::add_event_sources(
            &mut sources,
            &plan,
            field && origin.is_none(),
            reloadable || canvas_field_events,
            native_interactions
                || selection
                || growing_textarea
                || canvas_field_events
                || native_views
                || image_events.any()
                || input_controls,
        );
        native_hints |= crate::selection::native_hints(&plan)
            || padded_fields
            || scene_admission
            || alerts
            || visual_effects
            || snap
            || nav_chrome
            || hrefs
            || viewport
            || field_policy
            || hover
            || gestures
            || media
            || native_views
            || select_control
            || input_controls
            || material
            || box_shadow
            || transform
            || scroll_edge
            || refresh
            || motion
            || native_tab_bar
            || image_events.any();
        if alerts {
            sources.push(root().join("apple/swift/Dialogs.swift"));
        }
        if (development || simulator) && app == "apple-alerts" {
            sources.push(root().join("apple/tool/tests/alerts/Checks.swift"));
        }
        let paragraphs = reloadable || crate::selection::inline_paragraphs(&plan);
        typography |= paragraphs
            || crate::selection::typography(&plan)
            || native_hints
            || (own.is_core() && images);
        let every_row = resident.is_some() || (canvas && alerts && authored_inert);
        let ((mut header, mut registry), router) = if let Some(origin) = &origin {
            crate::selection::swift_origin_registry(&origin.envelope)?
        } else {
            let lists = resident.is_some() || crate::selection::reports(&plan);
            prebuilt::registry(every_row, lists, &bytes)?
        };
        navigation = router || dynamic_core;
        if owner.chain || owner.vertical_bar || owner.sidebar {
            sources.push(root().join("apple/swift/SessionChain.swift"));
        }
        if owner.enabled && navigation {
            sources.push(root().join("apple/swift/ContentOwners.swift"));
            if owner.sidebar && paths::sdk_version(&sdk)? >= (27, 0) {
                sources.push(root().join("apple/swift/TabSidebar.swift"));
            }
            if owner.chain || owner.vertical_bar || owner.sidebar {
                sources.push(root().join("apple/swift/NativeChain.swift"));
            }
        }
        own.register(
            &plan,
            Some(&map),
            navigation,
            images,
            native_hints,
            scene_admission,
            &mut header,
            &mut registry,
        )?;
        multiple_scenes = publication::supports_multiple_scenes(&plan);
        appearance = canvas
            || dynamic_core
            || colour_scopes
            || hover
            || material
            || box_shadow
            || transform
            || motion
            || native_tab_bar
            || crate::selection::appearance(&plan);
        let plan_paints = crate::selection::emits_paint(&plan);
        box_paint = plan_paints || reloadable || notes_checks;
        routed_paint = navigation && (reloadable || plan_paints);
        typography |= canvas;
        text_styles = field || typography || crate::selection::text_styles(&plan);
        let inline_controls =
            swift_link::text_sources(&mut sources, text_styles, typography, &plan, reloadable);
        if paragraphs {
            registry += include_str!("../../swift/InlineParagraph.swift");
        }
        swift_link::select_system_bars(&mut sources, &plan, reloadable && native_hints);
        request_catalogue = resident.is_some() || {
            let links = crate::selection::required_links(&bytes)?;
            links.requests.is_some() || links.transport.is_some()
        };
        reports = reloadable || crate::selection::reports(&plan);
        scroll = reloadable || crate::selection::native(&plan, "Scroll");
        if let Some(origin) = &origin {
            origin.check_view(text_styles, scroll || reports)?;
        }
        clock = reloadable || crate::selection::clock(&plan);
        image_reports = companion && resident.is_none() && reports;
        selected_inputs = if canvas {
            None
        } else if reloadable {
            Some(captured_inputs::CapturedInputs {
                clock: true,
                shown: true,
            })
        } else {
            captured_inputs::CapturedInputs::for_plan(
                &plan,
                clock,
                scroll || reports,
                companion,
                hosts.needs_shown_input(dialogs.is_some()),
            )
        };
        let worker_native_hints = native_hints && !uses_transform && !own.button_metrics;
        let worker_engine = swift_hooks::worker_engine_enabled(
            reports || own.button_metrics,
            uses_transform,
            clock,
            own.is_core(),
            text_styles,
            navigation,
            worker_native_hints,
            field,
            ibex_carrier,
            own.is_tier2(),
            !app_worlds.is_empty(),
            development,
            simulator,
            app_dir,
        ) && resident.is_none()
            && origin.is_none()
            && !owner.element_scroll
            && !canvas
            && !companion
            && !viewport
            && !alerts
            && !hrefs
            && !gestures
            && !media
            && !own.packages.selected()
            && !own.wakelock
            && !own.orientationlock
            && !image_events.any()
            && !select_control
            && !input_controls
            && !share
            && !open_url
            && (!material || own.button_metrics)
            && !box_shadow
            && !scroll_edge
            && !refresh
            && !motion
            && !native_tab_bar
            && !hover
            && !visual_effects
            && !snap
            && !nav_chrome
            && !field_policy
            && !crate::selection::native_hints(&plan)
            && !crate::selection::requires_label_breaks(&plan)
            && !scene_admission
            && dialogs.is_none()
            && selected_inputs.is_some();
        if worker_engine {
            header += swift_hooks::WORKER_ENGINE_C_HEADER;
            sources.push(root().join("apple/worker/CoreTextMeasure.swift"));
        }
        if own.button_metrics {
            button_metrics::emit(
                &plan,
                worker_engine,
                &mut sources,
                &mut header,
                &mut registry,
            );
        }
        own.emit_wall_clock(session_archive, worker_engine, &mut header, &mut registry);
        own.emit_image_sizes(
            images,
            selected_inputs,
            worker_engine,
            &mut header,
            &mut registry,
        );
        input_catalogue = selected_inputs.is_some();
        let captured = selected_inputs.is_some() && origin.is_none();
        let placement =
            list_placement::select(&plan, captured, companion, resident.is_some(), &mut sources)?;
        if let Some(selected) = selected_inputs.filter(|_| origin.is_none()) {
            if !app_worlds.is_empty() {
                selected.emit_worlds(&mut header, &mut registry);
            }
            selected.emit(
                &mut header,
                &mut registry,
                captured_inputs::LinkSelection {
                    native: native_hints && !worker_engine,
                    reports,
                    development,
                    inspect: simulator,
                    companion,
                    accessible: accessibility,
                    navigation,
                    core_in_app: navigation && own.is_core(),
                    styled: text_styles,
                    worker: worker_engine,
                },
            );
            if placement {
                list_placement::emit(selected.prefix(), &mut header, &mut registry);
            }
        }
        if authored_inert && !accessibility {
            sources.push(root().join("apple/swift/Accessibility.swift"));
        }
        if test_identifiers {
            if origin.is_some() {
                origin_product::identifiers(&mut header, &mut registry);
            } else if let Some(selected) = selected_inputs {
                selected.emit_identifiers(&mut header, &mut registry, worker_engine);
            }
        }
        let mut create = match (resident.is_some(), selected_inputs, text_styles) {
            (true, _, true) => "exact_host_styled_session".to_owned(),
            (true, _, false) => "exact_host_session".to_owned(),
            (false, Some(selected), _) => {
                let prefix = if companion {
                    selected.image_prefix()
                } else {
                    selected.prefix()
                };
                let style = if text_styles { "_styled" } else { "" };
                let scroll = if scroll || reports { "_inputs" } else { "" };
                format!("{prefix}create{style}{scroll}")
            }
            (false, None, true) => "exact_session_create_styled".to_owned(),
            (false, None, false) => "exact_session_create".to_owned(),
        };
        if let Some(dialogs) = dialogs {
            dialogs.emit(&mut create, &mut header, &mut registry);
        }
        if captured_input_checks {
            sources.push(root().join("apple/tool/tests/list/CapturedChecks.swift"));
        }
        if list_checks {
            sources.push(root().join("apple/tool/tests/list/ListChecks.swift"));
            fs::write(bundle.join("fixtures.json"), list_fixtures(app_dir)?)
                .map_err(|e| e.to_string())?;
        }
        if images && development && app == "apple-images" {
            sources.push(root().join("apple/tool/tests/images/ProductChecks.swift"));
        }
        if companion {
            let (image_header, image_swift) = images::image_api(scene_admission)?;
            header += &image_header;
            registry += &image_swift;
        }
        if images {
            images::attach_sources(&mut sources, image_events.any());
        }
        if resident.is_none() && selected_inputs.is_some() && origin.is_none() && !worker_engine {
            let measure_type = if text_styles {
                "ExactStyledMeasure"
            } else {
                "ExactMeasure"
            };
            header += &format!(
                "void *{create}(const uint8_t *, size_t, uint64_t, float, float, float, {measure_type}, void *);\n"
            );
        }
        let measure = if text_styles {
            "measureStyledText"
        } else {
            "measureText"
        };
        match canvas_product {
            Some(canvas) => canvas.emit_clock(&mut header, &mut registry),
            None if origin.is_some() => {
                origin_product::startup(
                    &mut header,
                    &mut registry,
                    &mut sources,
                    simulator,
                    clock,
                    probe,
                    origin.as_ref().and_then(|origin| origin.account.as_deref()),
                );
            }
            None if worker_engine => {
                registry += "func createAppSession(_ b: UnsafePointer<UInt8>?, _ n: Int, _ id: UInt64, _ w: Float, _ h: Float, _ font: Float, _ openAtCreation: Bool = true) -> UnsafeMutableRawPointer? { exact_worker_create_styled_ctx_inputs(b, n, id, w, h, font, createWorkerCoreTextContext, dropWorkerCoreTextContext, measureWorkerCoreText, appLinks(openAtCreation)) }\n";
            }
            None => {
                registry += &swift_hooks::create_app_session(&create, measure, resident.is_some())
            }
        }
        heading = navigation || crate::selection::heading(&plan);
        button = reloadable || crate::selection::native(&plan, "Button");
        let has_buttons = button || crate::selection::native(&plan, "Pressable");
        let scroll_touch = scroll && (has_buttons || hrefs || inline_controls);
        if has_buttons && !accessibility {
            registry += "@inline(__always) func hasButtonCaptions(_: Snapshot) -> Bool { true }\n";
        }
        if reports {
            sources.push(root().join("apple/swift/Reports.swift"));
            sources.push(root().join("apple/swift/RowRecycle.swift"));
        }
        if clock {
            sources.push(root().join("apple/swift/Wake.swift"));
        }
        if button || field || select_control || colour_scopes || hrefs {
            sources.push(root().join("apple/swift/Control.swift"));
        }
        if button || hosts.material {
            sources.push(root().join("apple/swift/ButtonCaption.swift"));
        }
        if button {
            sources.push(root().join("apple/swift/Button.swift"));
        }
        sharing::emit(
            selected_inputs,
            sharing::Commands {
                field_drain: field && field_commands,
                select_text: (reloadable && captured) || sharing::uses_select_text(&plan),
                replace_text: (reloadable && captured) || sharing::uses_replace_text(&plan),
                share,
                reveal: owner.element_scroll,
                open_url,
                scheme: (scheme || reloadable) && !canvas && origin.is_none(),
            },
            &mut sources,
            &mut header,
            &mut registry,
        );
        if field {
            captured_inputs::emit_field_entries(
                &mut sources,
                &mut header,
                &mut registry,
                captured_inputs::FieldEntries {
                    origin: origin.as_ref().map(origin::Origin::view_prefix),
                    canvas,
                    selected: selected_inputs,
                    companion,
                    submit: field_submit,
                    completion: crate::selection::field_completion(&plan),
                    image_queue_probe: simulator
                        && matches!(action, BuildAction::LinkImageFieldProbe),
                    commands: field_commands,
                    autofocus: reloadable || crate::selection::autofocus(&plan),
                    secure: canvas_product.map_or_else(
                        || resident.is_some() || crate::selection::secure_field_text(&plan),
                        |product| product.secure_field,
                    ),
                    shown: (origin.is_none() && selected_inputs.is_some_and(|inputs| inputs.shown))
                        || canvas_field_events,
                },
            );
        }
        captured_inputs::emit_installers(
            &mut header,
            &mut registry,
            canvas,
            resident_submit,
            [field_policy, field_submit, keys, hover, gesture_commits],
        );
        let check_fields = development && app == "apple-fields";
        for (selected, path) in [
            (field_keys, "apple/swift/FieldKeys.swift"),
            (hover, "apple/swift/Hover.swift"),
            (check_fields, "apple/tool/tests/fields/Checks.swift"),
            (scroll_touch, "apple/swift/ScrollTouch.swift"),
            (scroll_touch && button, "apple/swift/ScrollButton.swift"),
            (appearance, "apple/swift/Style.swift"),
            (heading, "apple/swift/Heading.swift"),
        ] {
            if selected {
                sources.push(root().join(path));
            }
        }
        if accessibility {
            fs::write(
                out.join("SceneAccessibility.swift"),
                if images {
                    exact_scene_images::ACCESSIBILITY_SWIFT
                } else {
                    exact_scene::ACCESSIBILITY_SWIFT
                },
            )
            .map_err(|e| e.to_string())?;
            sources.extend([
                out.join("SceneAccessibility.swift"),
                root().join("apple/swift/Accessibility.swift"),
            ]);
            if development && (accessibility_fixture || resident.is_some() && !canvas) {
                sources.extend(
                    ["Checks", "Reference", "Tree"]
                        .map(|n| root().join(format!("apple/tool/tests/accessibility/{n}.swift"))),
                );
            }
        }
        let image_accessibility_acceptance = simulator && images && accessibility && !canvas;
        if image_accessibility_acceptance {
            sources.push(root().join("apple/tool/tests/images/MixedChecks.swift"));
        }
        if gestures || layout_pan || back_guards {
            sources.push(root().join("apple/swift/GestureScroll.swift"));
        }
        let row_raster = swift_hooks::attach_optional_bridges(
            app_dir,
            ibex_carrier,
            (gestures, layout_pan, reports, development, simulator),
            &root(),
            &mut header,
            &mut sources,
        );
        own.set_ibex_carrier(ibex_carrier);
        delivery_json = delivery::prepare(app_dir, &mut header, &mut sources, &own.packages)?;
        own.select_plan_updates(delivery_json.is_some() || resident.is_some());
        auth = auth::prepare(&manifest, &mut header, &mut sources)?;
        if test_identifiers {
            sources.push(root().join("apple/swift/TestIdentifiers.swift"));
        }
        let ordinary_resident = resident.is_some_and(|(_, _, kind)| !kind.draws());
        let mut hooks = swift_hooks::SwiftHooks {
            radio_segments: hosts.radio_segments,
            appearance,
            heading,
            text_styles,
            typography,
            inline_controls,
            button,
            field,
            padded_fields,
            field_input: field_input || resident.is_some_and(|(_, _, kind)| kind.draws()),
            field_keys,
            textarea,
            growing_textarea,
            native_hints,
            vectors,
            hrefs,
            spring_links: resident.is_some() || crate::selection::spring_links(&plan),
            drag_links: resident.is_some() || crate::selection::drag_links(&plan),
            local_drops: resident.is_some() || crate::selection::local_drops(&plan),
            images,
            image_companion: companion,
            image_edges: images && (reloadable || images::uses_edges(&plan)),
            symbol_paint: images && (reloadable || images::uses_symbol_paint(&plan)),
            image_events,
            audio: own.audio,
            video,
            native_views,
            app_modules: own.packages.calls,
            select_control,
            slider,
            switch_control,
            file_picker,
            date_picker,
            material,
            box_shadow,
            transform,
            scroll_edge,
            refresh,
            motion,
            native_tab_bar,
            custom_fonts,
            hover,
            visual_effects,
            snap,
            document_head,
            test_identifiers,
            scene_content: navigation || alerts,
            scroll_only_automation_seed: matches!(
                action,
                BuildAction::LinkScrollOnlyAutomationSeed
            ),
            accessibility,
            colour_scopes,
            row_recycle: reports,
            row_raster,
            worker_engine,
            scroll,
            scroll_touch,
            viewport,
            fold_env,
            owner,
            clock,
            alerts,
            captured_shown: ordinary_resident
                || (origin.is_none() && selected_inputs.is_some_and(|s| s.shown)),
            captured_clock: ordinary_resident
                || canvas_product.is_some_and(|c| c.clock)
                || (origin.is_none() && selected_inputs.is_some_and(|s| s.clock)),
            canvas,
            worlds: !app_worlds.is_empty(),
            world_selector: world_surface_selector(&plan, default_world),
            contact_surfaces: contact_surfaces.clone(),
            sdui,
            canvas_field_events,
            resident: resident.is_some(),
            development,
            observation: simulator_checks || notes_checks,
            simulator_nav_walk: simulator_checks && navigation && resident.is_none(),
            notes_acceptance: notes_checks,
            tabs_acceptance: development && app == "apple-tabs",
            navigation_acceptance,
            appearance_acceptance,
            alerts_acceptance: (development || simulator) && app == "apple-alerts",
            fields_acceptance: check_fields,
            image_acceptance: images && development && app == "apple-images",
            list_acceptance: list_checks,
            image_accessibility_acceptance,
            accessibility_acceptance: accessibility
                && development
                && (accessibility_fixture || (resident.is_some() && !canvas)),
            vector_acceptance: vectors && development && app.starts_with("apple-vectors"),
            scene_admission_acceptance,
            canvas_acceptance: canvas_product.is_some_and(|product| simulator && product.fixture),
            captured_input_acceptance: captured_input_checks,
            nested_paging_fixture,
            dialog_access_fixture,
            nav_pop_acceptance,
            native_callback_acceptance,
            ibex_carrier,
            gestures,
            layout_pan,
            gesture_commits,
            tier2_text: own.is_tier2(),
            tier2_stress_lab: own.has_tier2_stress_lab(),
            delivery: delivery::hooks(&delivery_json, &origin, probe),
            auth: auth.as_deref().map(auth::hooks),
            ..Default::default()
        };
        hooks.prepare_background(&identifier, &manifest, &plan, app_bytecode.as_deref())?;
        hooks.configure_window_hosts(
            &plan,
            navigation,
            navigation
                && canvas_product.is_none()
                && origin.is_none()
                && (selected_inputs.is_none() || own.is_core()),
            text_styles,
            development,
            dynamic_core,
        );
        has_acceptance = hooks.has_acceptance();
        hooks.select_header_search(search && origin.is_none(), &mut sources);
        hooks.select_chrome_extras(nav_chrome, &plan, reloadable, &mut sources);
        hooks.select_menus(
            &mut registry,
            &mut sources,
            nav_chrome,
            own.bar_menus && alerts,
            hrefs
                && (resident.is_some()
                    || dynamic_core
                    || crate::selection::native_property(
                        &plan,
                        &[exact_schema::PropId::ContextPopover],
                    )),
            images,
        );
        hooks.select_list_paint(&plan, dynamic_core || ordinary_resident, &mut sources);
        hooks.emit(&mut registry);
        let haptic_commands = own.select_haptic_commands(&plan, &hooks);
        let prefix = haptics::action_prefix(origin.as_ref(), selected_inputs, worker_engine);
        hooks.select_foreground_blur(&plan, reloadable, &mut registry, &mut sources);
        if own.clipboard_writer {
            clipboard::link(prefix, &mut header, &mut registry, &mut sources);
        }
        own.link_screen_requests(prefix, &mut header, &mut registry, &mut sources)?;
        let press_feedback = haptics::link_press(&plan, reloadable, &mut registry, &mut sources);
        haptics.link(
            haptic_commands.then_some(prefix),
            press_feedback || gestures || !app_worlds.is_empty(),
            &mut header,
            &mut registry,
            &mut sources,
        );
        let transport = account_origin::transport(transport, origin.as_ref());
        let launch_transport =
            transport && resident.is_none() && (dynamic_core || !plan.fetches.is_empty());
        launch_marks = development && launch_transport;
        registry += &swift_hooks::launch_hooks(
            launch_marks,
            audit_launch.is_some(),
            launch_transport,
            origin.as_ref().is_some_and(|o| o.account.is_none()) && simulator_checks,
            simulator_checks,
        );
        if let Some(target) = app_target {
            if let Some(entry) = crate::admit::fresh_entry(&plan, &target.json)? {
                registry += &format!(
                    "func freshWindowLocation(_: ScreenController) -> String {{ {entry:?} }}\n"
                );
            }
        }
        fs::write(out.join("Links.h"), header).map_err(|e| e.to_string())?;
        fs::write(out.join("Links.swift"), registry).map_err(|e| e.to_string())?;
        sources.push(out.join("Links.swift"));
        if development {
            fs::write(
                bundle.join("hello.sites"),
                map.development_table(&bytes, resident.map(|_| app_dir).unwrap_or(&root()))?,
            )
            .map_err(|e| e.to_string())?;
            if resident.is_some() {
                fs::write(
                    bundle.join("hello.selections"),
                    map.selection_table(&bytes, app_dir)?,
                )
                .map_err(|e| e.to_string())?;
            }
        }
        images::refresh_assets(
            &bundle,
            app_dir,
            images
                || canvas
                || media
                || !hosts.app_fonts.is_empty()
                || crate::selection::drag_assets(&plan),
        )?;
        haptics.stage(&bundle)?;
        let stacks_file = bundle.join("font-stacks.json");
        if stacks_file.exists() {
            let _ = fs::remove_file(&stacks_file);
        }
        if let Some(stacks_json) = exact_apple_stamp::plist::serialize_custom_font_stacks(&plan) {
            fs::write(&stacks_file, stacks_json).map_err(|e| e.to_string())?;
        }
        delivery::stage_bundle_assets(
            &bundle,
            delivery_json.as_deref(),
            origin.as_ref(),
            &bytes,
            app_bytecode.as_deref(),
        )?;
        if app == "notes" {
            fs::write(bundle.join("fixtures.json"), "[]").map_err(|e| e.to_string())?;
        }
        let (scene_h, scene_swift) = own.scene_headers(
            scene_admission,
            vectors,
            native_hints,
            typography,
            images || companion,
        );
        fs::write(out.join("Scene.h"), scene_h).map_err(|e| e.to_string())?;
        fs::write(out.join("Scene.swift"), scene_swift).map_err(|e| e.to_string())?;
        motion::emit_wire_sources(&out, own.is_tier2(), box_shadow, motion, &mut sources)?;
        sources.extend([
            out.join("Scene.swift"),
            root().join("apple/swift/Applier.swift"),
            root().join("apple/swift/ApplierTake.swift"),
            root().join("apple/swift/ApplierApply.swift"),
            root().join("apple/swift/Snapshot.swift"),
            root().join("apple/scene/SceneReads.swift"),
        ]);
        if transport {
            let carrier_prefix = if worker_engine {
                Some("exact_worker_")
            } else {
                selected_inputs.map(captured_inputs::CapturedInputs::prefix)
            };
            transport::select(
                &plan,
                &out,
                &sdk,
                &triple,
                development,
                carrier_prefix,
                dynamic_core,
                &mut sources,
            )?;
        }
        swift_hooks::attach_navigation_hosts(
            navigation,
            !plan.route_splits.is_empty(),
            development,
            &root(),
            &mut sources,
        );
        swift_hooks::attach_development_sources(
            resident.is_some(),
            navigation_acceptance,
            development,
            notes_checks,
            app,
            &root(),
            &mut sources,
        );
    } else {
        sources.push(root().join("apple/swift/Reference.swift"));
    }
    publication::add_launch_sources(&mut sources, &out, options, launch_marks, audit_launch)?;
    let vector_acceptance = vectors && development && app.starts_with("apple-vectors");
    let counted = probe.is_some_and(|p| p.name == "counted");
    swift_link::compile_and_link(
        &swift_link::SwiftLinkInputs {
            shared_host,
            manifest: &manifest,
            app,
            app_dir,
            out: &out,
            bundle: &bundle,
            executable: &executable,
            names: &names,
            identifier: &identifier,
            sdk_name,
            sdk: &sdk,
            triple: &triple,
            minimum_os: &minimum_os,
            swift_cache_root,
            archive_root: &archive_root,
            options,
            platform,
            flavor,
            compile_only,
            unused,
            observed,
            launch_marks,
            launch_link,
            notes_checks,
            multiple_scenes,
            resident,
            canvas_product,
            origin: origin.as_ref(),
            probe,
            selected_inputs,
            app_worlds: &app_worlds,
            two_contacts: !contact_surfaces.is_empty(),
            delivery_json: delivery_json.as_deref(),
            auth: auth.as_deref(),
            own: &own,
            images,
            image_load: image_events.any(),
            hosts: &hosts,
            vectors,
            sdui,
            canvas,
            canvas_images,
            native_hints,
            scene_admission,
            field_change,
            has_acceptance,
            scroll,
            accessibility_hidden,
            reports,
            image_reports,
            clock,
            heading,
            button,
            field,
            defines: &[
                (field_policy, "FIELD_POLICY"),
                (field_input, "FIELD_INPUT"),
                (field_keys, "FIELD_KEYS"),
                (hover, "HOVER"),
                (appearance, "APPEARANCE"),
                (box_paint, "BOX_PAINT"),
                (text_styles, "TEXT_STYLES"),
                (typography, "TYPOGRAPHY"),
                (native_hints, "NATIVE_HINTS"),
                (alerts, "ALERTS"),
                (dialog_commands, "DIALOG_COMMANDS"),
                (back_guards, "BACK_GUARDS"),
                (prompt_fields, "PROMPT_FIELDS"),
                (visual_effects, "VISUAL_STYLE"),
                (snap, "SNAP"),
                (nav_chrome, "NAV_CHROME"),
                (hrefs, "HREFS"),
                (viewport, "VIEWPORT"),
                // This flag links didMoveToWindow even without navigation or a canvas.
                (
                    document_head || own.wakelock || own.orientationlock,
                    "DOCUMENT_HEAD",
                ),
                (landmarks, "LANDMARKS"),
                (status_announcements, "STATUS_ANNOUNCEMENTS"),
                (authored_inert, "AUTHORED_INERT"),
                (colour_scopes, "COLOUR_SCOPES"),
                (development && app == "apple-tabs", "TABS_ACCEPTANCE"),
                (images, "IMAGES"),
                (image_control_hit, "IMAGE_CONTROL_HIT"),
                (vectors, "VECTORS"),
                (vector_acceptance, "VECTOR_ACCEPTANCE"),
                (accessibility, "ACCESSIBILITY"),
                (test_identifiers, "TEST_IDENTIFIERS"),
                (counted, "ORIGIN_ROW_REUSE"),
                (navigation, "NAVIGATION"),
                (routed_paint, "ROUTED_PAINT"),
                (app == "notes", "NOTES"),
                (reference, "REFERENCE"),
                (development, "DEVELOPMENT"),
            ],
            text_styles,
            typography,
            keyboard_host,
            test_identifiers,
            navigation,
            nested_paging_fixture,
            scene_admission_acceptance,
            dialog_access_fixture,
            nav_pop_acceptance,
            native_callback_acceptance,
            session_archive,
            ibex_carrier,
            companion,
            input_catalogue,
            request_catalogue,
        },
        sources,
        action,
    )
}

#[path = "../../transport/build.rs"]
mod transport;
pub use transport::{byte_specimens, carrier_bindings};

#[cfg(test)]
#[path = "launch_link_tests.rs"]
mod launch_link_tests;

#[cfg(test)]
mod origin_tests;

#[cfg(test)]
mod origin_product_tests;
