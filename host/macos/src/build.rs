//! Core-product selection, Swift compilation, and atomic `.app` assembly for macOS (`LLP 1252` D1).

#[path = "compatibility.rs"]
mod compatibility;
#[path = "prebuilt.rs"]
mod prebuilt;
pub const HOST_PACK_ERROR: &str = "macOS host pack: ";
#[path = "publish.rs"]
mod publish;
use publish::{copy_dir_recursive, directory_bytes};

pub use crate::links::emit_links;
use crate::package::{self, MacosPackage, ReleaseOptions};
pub use crate::select::{macos_target_triple, select_for_plan, swift_target_triple, SelectedPlan};
use crate::{
    admit::format_refusal_guidance, plist::render_plan_plist, select, MacosAppConfig,
    MacosBuildOptions, MacosProduct,
};
use exact_apple_tool::{
    build::{
        build_target_core_archive, build_target_dynamic_core_archive,
        build_target_origin_archive_with_options, build_target_world_archive_with_options,
        core_archive_recipe, delivery, link_swift_product,
        native_views::{local, reuse},
        scene_headers,
    },
    root, run_swift, sdk_tool, selection, strings,
};
use exact_plan::Plan;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// Swift files linked into every app, development host and signed window exercise.
pub const HOST_SOURCES: &[&str] = &[
    "App.swift",
    "Snapshot.swift",
    "SessionView.swift",
    "Applier.swift",
    "Text.swift",
    "IdentifiedView.swift",
    "Borders.swift",
    "Controls.swift",
    "Input.swift",
    "WindowHit.swift",
];

/// Compile `app_dir/app.contract`, returning either an ordinary plan or a local-first Origin
/// collection envelope (`apps/notes/fixtures/local`, `LLP 1172.026.006`).
pub fn compile_app_or_origin(app_dir: &Path) -> Result<(Plan, Vec<u8>, Option<Vec<u8>>), String> {
    let (plan, _, envelope) = compile_mapped_app(app_dir, None)?;
    let bytes = plan.encode();
    Ok((plan, bytes, envelope))
}

fn compile_mapped_app(
    app_dir: &Path,
    inputs: Option<&mut Vec<PathBuf>>,
) -> Result<(Plan, contract::SourceMap, Option<Vec<u8>>), String> {
    let entry = app_dir.join("app.contract");
    if !entry.is_file() {
        return Err(format!(
            "missing {}; run `exact build macos` in a Contract app directory",
            entry.display()
        ));
    }
    let mut session = contract::CompileSession::new();
    let compile = |session: &mut contract::CompileSession| {
        session.compile_path_ported_for_target(&entry, "macos")
    };
    let result = if let Some(inputs) = inputs {
        let (result, paths) = session.observe_source_paths(compile);
        inputs.extend(paths);
        result
    } else {
        compile(&mut session)
    };
    match result.map_err(|errors| contract::format_compile_errors(&errors))? {
        contract::PortCompiled::Ordinary(plan, map) => Ok((plan, map, None)),
        contract::PortCompiled::Collection(coll) => {
            crate::admit::admit_collection(&coll)?;
            Ok((coll.plan.into_plan(), coll.map, Some(coll.envelope)))
        }
    }
}

/// Compile `app_dir/app.contract` (resolving sibling `.forma` / `.contract` files via `contract`).
pub fn compile_app_plan(app_dir: &Path) -> Result<(Plan, Vec<u8>), String> {
    let (plan, bytes, _) = compile_app_or_origin(app_dir)?;
    Ok((plan, bytes))
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

// Clang records module paths in its cache. An alias of the same directory
// can otherwise import a module twice when rebuilding the bridging header.
fn compiler_work_dir(output: &Path) -> Result<PathBuf, String> {
    let work = output.join("work");
    fs::create_dir_all(&work).map_err(|e| format!("create {}: {e}", work.display()))?;
    let path = work
        .canonicalize()
        .map_err(|e| format!("resolve {}: {e}", work.display()))?;
    if path.to_str().is_none() {
        return Err("choose a build directory with a UTF-8 path".into());
    }
    Ok(path)
}

fn compile_clock(
    work_dir: &Path,
    minimum_os: &str,
    reuse_host: bool,
) -> Result<(String, String, PathBuf), String> {
    let ws = root();
    let sdk = sdk_tool("xcrun", &strings(&["--sdk", "macosx", "--show-sdk-path"]))
        .map_err(|e| format!("locate macOS SDK: {e:?}"))?;
    let swift_triple = swift_target_triple(minimum_os);
    let clock = strings(&[
        "--sdk",
        "macosx",
        "clang",
        "-target",
        &swift_triple,
        "-isysroot",
        &sdk,
        "-O2",
        "-I",
        ws.join("apple/include").to_str().unwrap(),
        "-c",
        ws.join("apple/swift/Clock.c").to_str().unwrap(),
    ]);
    let clock_o = if reuse_host {
        reuse::clock_object(work_dir, &clock)
            .map_err(|e| format!("compile macOS Clock.c: {e:?}"))?
    } else {
        let path = work_dir.join("Clock.o");
        package::checked(
            Command::new("xcrun").args(&clock).arg("-o").arg(&path),
            "compiling Clock.c failed",
        )?;
        path
    };

    Ok((sdk, swift_triple, clock_o))
}

fn swift_driver(triple: &str, sdk: &str) -> Vec<String> {
    strings(&["--sdk", "macosx", "swiftc", "-target", triple, "-sdk", sdk])
}

fn swift_imports(work: &Path) -> Vec<String> {
    strings(&[
        "-parse-as-library",
        "-swift-version",
        "5",
        "-import-objc-header",
        work.join("Bridge.h").to_str().unwrap(),
        "-I",
        work.to_str().unwrap(),
        "-I",
        root().join("apple/include").to_str().unwrap(),
    ])
}

fn frameworks(s: &SelectedPlan) -> Vec<String> {
    let mut names = vec!["AppKit", "CoreText", "QuartzCore", "Security"];
    if s.archive_plan.images {
        names.push("ImageIO");
    }
    if s.webview {
        names.push("WebKit");
    }
    if s.video || s.worlds {
        names.push("AVFoundation");
    }
    if s.worlds {
        names.extend(["Metal", "MetalPerformanceShaders", "GameController"]);
    }
    names
        .into_iter()
        .flat_map(|name| strings(&["-framework", name]))
        .collect()
}

fn host_sources(s: &SelectedPlan, work: &Path, calls: bool) -> Vec<PathBuf> {
    let ws = root();
    let dir = ws.join("host/macos/swift");
    let mut sources: Vec<_> = HOST_SOURCES.iter().map(|f| dir.join(f)).collect();
    let chrome = s.nav_chrome || s.material || s.router || s.multi_window || s.workspace;
    let menus = s.dialogs || s.menus || s.shortcuts || s.context_menus;
    let shadow = s.box_shadow && s.native_hints;
    let rules = chrome || menus || s.field || s.field_keys;
    for (enabled, name) in [
        (rules, "WorkspaceRules"),
        (s.workspace, "Workspace"),
        (s.workspace, "Documents"),
        (calls, "Calls"),
        (s.scroll, "Scroll"),
        (s.scroll, "RowRecycle"),
        (s.router, "Router"),
        (s.dialogs, "Dialogs"),
        (menus, "Menus"),
        (s.segmented_controls(), "TabStrip"),
        (s.form_controls && s.native_hints, "FormControls"),
        (shadow, "BoxShadow"),
        (chrome, "Chrome"),
        (s.field, "DragDrop"),
        (s.origin, "OriginStartup"),
        (s.video, "VideoView"),
        (s.worlds, "WorldView"),
        (s.field, "Field"),
        (s.field && s.recipient_fields, "Recipients"),
        (s.tier2, "GlyphText"),
        (s.archive_plan.images, "Images"),
        (s.vectors, "Vectors"),
        (s.transport, "TransportHost"),
        (s.clock, "Wake"),
        (s.custom_fonts, "Fonts"),
        (s.archive_plan.development, "ControlServer"),
    ] {
        if enabled {
            sources.push(dir.join(format!("{name}.swift")));
        }
    }
    for (enabled, path) in [
        (s.native_views, "apple/native-views/NativeViewHost.swift"),
        (s.worker_engine, "apple/worker/CoreTextMeasure.swift"),
        (s.tier2, "apple/selection/GlyphLayout.swift"),
        (
            s.webview,
            "modules/packages/webview/swift/ExactWebView.swift",
        ),
        (s.worlds, "apple/world/swift/WorldAudio.swift"),
        (s.worlds, "apple/world/swift/WorldGamepads.swift"),
        (s.vectors, "apple/vectors/swift/VectorRecord.swift"),
        (s.transport, "apple/transport/Carrier.swift"),
    ] {
        if enabled {
            sources.push(ws.join(path));
        }
    }
    if shadow {
        sources.push(work.join("ShadowWire.swift"));
    }
    if s.tier2 {
        sources.push(work.join("ExglWire.swift"));
    }
    sources.extend([work.join("Scene.swift"), work.join("Links.swift")]);
    sources
}

fn swift_job_flags(work: &Path, release: bool, help: &str) -> Vec<String> {
    let mut flags = if release {
        strings(&["-Osize", "-g", "-emit-object"])
    } else {
        strings(&["-Onone", "-D", "DEVELOPMENT"])
    };
    flags.push("-whole-module-optimization".into());
    // Swift keys the job on the precompiled header path. Give it a stable
    // directory under the build lock, outside the disposable generation.
    flags.extend(reuse::swift_cache_options(work, help));
    flags
}

#[cfg(all(test, unix))]
#[path = "build_tests.rs"]
mod tests;

/// Build an atomic native macOS `.app` bundle for the Contract app at `app_dir`.
pub fn build_app(app_dir: &Path, options: &MacosBuildOptions) -> Result<MacosProduct, String> {
    build_artifacts(app_dir, options, &ReleaseOptions::default())
        .map(|(product, _)| product)
        .map_err(|e| e.to_string())
}

/// A target refusal is actionable even on a machine with a working toolchain.
#[derive(Debug)]
pub enum BuildError {
    Admission(String),
    Presentation(Box<PresentationFailure>),
    Tool(String),
}

/// The same compiled source that produced the refused bindings and handlers.
pub struct PresentationFailure {
    pub plan: Plan,
    pub map: contract::SourceMap,
    pub refusals: Vec<crate::MacosAdmissionRefusal>,
}

impl std::fmt::Debug for PresentationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PresentationFailure")
            .field("refusals", &self.refusals)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Admission(message) | Self::Tool(message) => f.write_str(message),
            Self::Presentation(failure) => {
                for (idx, refusal) in failure.refusals.iter().enumerate() {
                    if idx > 0 {
                        f.write_str("\n")?;
                    }
                    f.write_str(&refusal.message)?;
                    if let Some(hint) = &refusal.guidance {
                        if !refusal.message.ends_with(hint) {
                            write!(f, "; fix: {hint}")?;
                        }
                    }
                }
                Ok(())
            }
        }
    }
}

struct PresentedApp {
    plan: Plan,
    plan_bytes: Vec<u8>,
    origin_envelope: Option<Vec<u8>>,
    packages: local::Packages,
    resources: crate::resources::Resources,
}

fn compile_presented_app(
    app_dir: &Path,
    inputs: Option<&mut Vec<PathBuf>>,
) -> Result<PresentedApp, BuildError> {
    let (plan, map, envelope) =
        compile_mapped_app(app_dir, inputs).map_err(BuildError::Admission)?;
    let (refusals, _) = crate::admit::plan_refusals(&plan, app_dir, envelope.is_some());
    if !refusals.is_empty() {
        return Err(BuildError::Presentation(Box::new(PresentationFailure {
            plan,
            map,
            refusals,
        })));
    }
    Ok(PresentedApp {
        resources: crate::resources::plan(app_dir).map_err(BuildError::Admission)?,
        packages: local::macos(&plan, app_dir).map_err(BuildError::Admission)?,
        plan_bytes: plan.encode(),
        plan,
        origin_envelope: envelope,
    })
}

impl From<String> for BuildError {
    fn from(message: String) -> Self {
        Self::Tool(message)
    }
}

/// Compile and check all requested products in one private generation.
pub fn build_artifacts(
    app_dir: &Path,
    options: &MacosBuildOptions,
    release: &ReleaseOptions<'_>,
) -> Result<(MacosProduct, Option<MacosPackage>), BuildError> {
    if !options.release && (release.dmg || release.notary_profile.is_some()) {
        return Err(BuildError::Tool(
            "packaging requires a macOS release".into(),
        ));
    }
    if release.notary_profile.is_some_and(|p| {
        p.trim().is_empty()
            || options.unsigned
            || !options
                .signing_identity
                .as_deref()
                .is_some_and(|s| !matches!(s.trim(), "" | "-"))
    }) {
        return Err(BuildError::Tool(
            "notarization requires a keychain profile and a Developer ID identity".into(),
        ));
    }
    if !cfg!(target_os = "macos") {
        return Err(BuildError::Tool(
            "building a native macOS .app requires macOS with the Xcode macOS SDK".into(),
        ));
    }
    let app_dir = app_dir
        .canonicalize()
        .map_err(|e| format!("resolve {}: {e}", app_dir.display()))?;
    let mut config = MacosAppConfig::load(&app_dir).map_err(BuildError::Admission)?;
    if let Some(id) = &options.bundle_id_override {
        config.bundle_id = id.clone();
    }
    if let Some(v) = &options.version_override {
        config.version = v.clone();
    }
    if let Some(b) = &options.build_number_override {
        config.build_number = b.clone();
    }
    config.validate()?;

    let compiled = compile_presented_app(&app_dir, None)?;
    let documents =
        crate::reader::documents(&compiled.plan, &app_dir, compiled.origin_envelope.is_some())
            .map_err(BuildError::Admission)?;
    build_compiled(
        &app_dir, config, options, compiled, release, None, documents, None,
    )
    .map_err(BuildError::Tool)
}

fn build_compiled(
    app_dir: &Path,
    mut config: MacosAppConfig,
    options: &MacosBuildOptions,
    PresentedApp {
        plan,
        plan_bytes,
        origin_envelope,
        packages,
        resources,
    }: PresentedApp,
    release: &ReleaseOptions<'_>,
    generation: Option<u64>,
    documents: Vec<(usize, String)>,
    mut decision: Option<(&Path, serde_json::Value)>,
) -> Result<(MacosProduct, Option<MacosPackage>), String> {
    let use_pack = release.host_pack.is_some() || release.export_host_pack;
    let plan_digest = sha256_hex(origin_envelope.as_deref().unwrap_or(&plan_bytes));
    config.validate_workspace(&plan)?;
    let launch_sources = crate::launch::sources(app_dir, &config.launch)?;
    let ibc = crate::calls::compile(
        &plan,
        app_dir,
        &config,
        origin_envelope.is_some(),
        options.release,
    )?;
    config.url_schemes = packages.url_schemes();
    let mut selected = select::select_with_modules(
        &plan,
        &config,
        options.release,
        packages.local_views(),
        packages.calls,
    );
    if config.store {
        selected.archive_plan.mac_store = Some(app_dir.join("store.rs"));
        selected.archive_plan.mac_store_package = crate::calls::store_package(app_dir, use_pack)?;
    }
    if origin_envelope.is_some() {
        selected.origin = true;
        selected.archive_plan.ibex_carrier = false;
        selected.no_std = false;
        selected.styled_measure = true;
        selected.captured = None;
        selected.archive_plan.piece = "origin".to_owned();
        // `exact-apple-origin` supports the full capability-selected scene catalogue
        // (vectors, images, native hints, dialogs, typography, scene admission) on macOS,
        // while keeping `tier2` and `custom_fonts` off until wired into Origin.
        selected.archive_plan.tier2 = false;
        selected.tier2 = false;
        selected.custom_fonts = false;
    }

    let baked_vectors = if selected.vectors {
        Some(exact_vector::bake(&plan).map_err(|e| format!("bake vectors.bin: {e}"))?)
    } else {
        None
    };
    let font_stacks_json = if selected.custom_fonts && !selected.origin {
        exact_core_link::serialize_custom_font_stacks(&plan)
    } else {
        None
    };

    let mut out_dir = options
        .out_dir
        .clone()
        .unwrap_or_else(|| app_dir.join(".exact/build/macos"));
    resources.check_output(&out_dir)?;
    // Keep build caches outside the disposable generation.
    let work_dir = compiler_work_dir(&out_dir)?;
    if let Some(id) = generation {
        out_dir = out_dir.join(format!("app-gen-{id}"));
        fs::create_dir_all(&out_dir).map_err(|e| format!("create {}: {e}", out_dir.display()))?;
    }

    let lock = fs::File::create(work_dir.join(".mac-build.lock")).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|e| {
        format!(
            "lock {}: {e}. Choose a separate build directory",
            work_dir.display()
        )
    })?;
    let stage = package::private_stage(&out_dir, ".mac-build-")?;
    let stage_root = stage.path();
    let mut delivery_header = String::new();
    let mut delivery_sources = Vec::new();
    let delivery_json = delivery::prepare(
        app_dir,
        &mut delivery_header,
        &mut delivery_sources,
        &packages,
    )
    .map_err(|e| format!("configure Mac updates: {e:?}"))?;
    if delivery_json.is_some() && selected.origin {
        return Err("macOS signed updates require an ordinary plan. Remove delivery.json from this Origin build.".into());
    }
    if use_pack && (selected.origin || delivery_json.is_some() || app_has_worlds(app_dir)?) {
        return Err("macOS host packs need a single Core archive. Omit host-pack flags for Origin, delivery or Metal world builds.".into());
    }
    let pack_dir = stage_root.join(prebuilt::DIRECTORY);
    let world_build = if !selected.origin {
        build_target_world_archive_with_options(
            app_dir,
            macos_target_triple(),
            &work_dir,
            options.release,
            !options.release,
        )
        .map_err(|e| format!("build macOS Metal world archive: {e:?}"))?
    } else {
        None
    };
    let world_archive = world_build.map(|(archive, _)| archive);
    if world_archive.is_some() {
        selected.worlds = true;
        selected.archive_plan.worlds = true;
        selected.no_std = false;
        selected.styled_measure = true;
    }

    if selected.origin
        || selected.worlds
        || use_pack
        || generation.is_some()
        || delivery_json.is_some()
    {
        selected.worker_engine = false;
    }

    // Origin, stores, worlds and signed updates can supply app-specific host inputs.
    let local_dev =
        !options.release && !selected.origin && !selected.worlds && delivery_json.is_none();
    let reuse_host =
        local_dev && !config.store && launch_sources.is_empty() && packages.can_reuse_host();
    let share = local_dev
        && !use_pack
        && decision.is_some()
        && packages.shares_compiler_work()
        && (reuse_host || ((config.store || !launch_sources.is_empty()) && !packages.selected()));

    // Shared Rust and Swift builds have disjoint outputs and can run together.
    enum Archive {
        Built(PathBuf),
        Shared { core: PathBuf, links: String },
    }
    let mut layers = None;
    let (archive, origin_reg_h, origin_reg_swift) = if let Some(envelope) = &origin_envelope {
        let (arc, rh, rs) = build_target_origin_archive_with_options(
            &work_dir,
            macos_target_triple(),
            Some(&config.minimum_os),
            envelope,
            selected.clock,
            &selected.archive_plan.catalogue,
            selected.archive_plan.images,
            selected.archive_plan.literal_colours,
            options.release,
            false,
        )
        .map_err(|e| format!("build macOS Origin staticlib: {e:?}"))?;
        (Archive::Built(arc), Some(rh), Some(rs))
    } else {
        let emit = if reuse_host || share {
            exact_core_link::emit_appkit_development
        } else {
            exact_core_link::emit_appkit
        };
        let links_source = emit(
            &plan,
            selected.archive_plan.images,
            selected.archive_plan.tier2,
            selected.native_hints,
            selected.scene_admission,
        )
        .map_err(|e| {
            let raw = e.to_string();
            match format_refusal_guidance(&raw).1 {
                Some(hint) => {
                    format!("exact-core-link did not admit plan whole: {raw}; fix: {hint}")
                }
                None => format!("exact-core-link did not admit plan whole: {raw}"),
            }
        })?;
        if share {
            layers = decision
                .as_ref()
                .and_then(|(output, _)| publish::native_workspace(&root(), output, &links_source));
        }
        let archive = if let Some((core, _, _)) = &layers {
            if let Some(package) = &mut selected.archive_plan.mac_store_package {
                package.local_target(&work_dir);
            }
            Archive::Shared {
                core: core.clone(),
                links: links_source,
            }
        } else {
            Archive::Built(prebuilt::archive(
                &work_dir,
                stage_root,
                &selected,
                &links_source,
                release,
            )?)
        };
        (archive, None, None)
    };

    let local_work = work_dir;
    let work_dir = layers
        .as_ref()
        .map_or(&local_work, |(_, swift, _)| swift)
        .clone();
    if let Some((_, report)) = &mut decision {
        report["native_cache"] = match &layers {
            Some((core, _, _)) => serde_json::json!({
                "scope": "shared", "core_slot": core.file_name().and_then(|s| s.to_str()),
            }),
            None => serde_json::json!({"scope": "local"}),
        };
    }

    // 2. Write matching Scene.h / Scene.swift, Links.h / Links.swift, and Bridge.h.
    let (scene_h, scene_swift) = scene_headers(
        selected.scene_admission,
        selected.archive_plan.catalogue.starts_with("rust-vectors"),
        selected.native_hints,
        selected.typography || selected.archive_plan.images,
        selected.archive_plan.images,
        selected.archive_plan.tier2,
    );
    fs::write(work_dir.join("Scene.h"), scene_h).map_err(|e| e.to_string())?;
    fs::write(work_dir.join("Scene.swift"), scene_swift).map_err(|e| e.to_string())?;
    if selected.tier2 {
        fs::write(work_dir.join("ExglWire.swift"), exact_scene::EXGL_SWIFT)
            .map_err(|e| e.to_string())?;
    }
    if selected.box_shadow && selected.native_hints {
        fs::write(work_dir.join("ShadowWire.swift"), exact_scene::SHADOW_SWIFT)
            .map_err(|e| e.to_string())?;
    }
    let ws = root();
    if selected.worlds {
        fs::copy(
            ws.join("apple/world/include/exact_world.h"),
            work_dir.join("exact_world.h"),
        )
        .map_err(|e| format!("copy exact_world.h: {e}"))?;
        if selected.archive_plan.development {
            fs::copy(
                ws.join("apple/world/include/exact_world_snapshot.h"),
                work_dir.join("exact_world_snapshot.h"),
            )
            .map_err(|e| format!("copy exact_world_snapshot.h: {e}"))?;
        }
    }
    if selected.transport {
        fs::copy(
            ws.join("apple/transport/Carrier.h"),
            work_dir.join("Carrier.h"),
        )
        .map_err(|e| format!("copy Carrier.h: {e}"))?;
    }
    let (mut links_h, mut links_swift) =
        crate::links::emit_with_updates(&selected, delivery_json.is_some(), ibc.is_some());
    links_h.push_str(&delivery_header);
    let update_archive = delivery_json
        .as_ref()
        .map(|_| delivery::target_archive(macos_target_triple()))
        .transpose()
        .map_err(|e| format!("build Mac update archive: {e:?}"))?;
    if let Some(rh) = origin_reg_h {
        links_h.push_str(&rh);
    }
    if let Some(rs) = origin_reg_swift {
        links_swift.push_str("\n// Origin link registry\n");
        links_swift.push_str(&rs.replace("import AppKit\n", ""));
    }
    fs::write(work_dir.join("Links.h"), links_h).map_err(|e| e.to_string())?;
    fs::write(work_dir.join("Links.swift"), links_swift).map_err(|e| e.to_string())?;
    let mut bridge = String::new();
    if selected.native_hints {
        bridge.push_str("#define NATIVE_HINTS 1\n");
    }
    if selected.scene_admission {
        bridge.push_str("#define SCENE_ADMISSION 1\n");
    }
    if selected.archive_plan.images {
        bridge.push_str("#define IMAGES 1\n");
    }
    if selected.vectors {
        bridge.push_str("#define VECTORS 1\n");
    }
    bridge.push_str("#include \"Session.h\"\n#include \"Clock.h\"\n#include \"Links.h\"\n");
    fs::write(work_dir.join("Bridge.h"), bridge).map_err(|e| e.to_string())?;

    // 3. Compile Clock.c and link the Swift AppKit presenter against the single Rust archive.
    let (sdk, swift_triple, clock_o) = compile_clock(&work_dir, &config.minimum_os, reuse_host)?;

    let exec_name = config.executable_name();
    let stage_bundle = stage_root.join(format!("{exec_name}.app"));
    let contents_dir = stage_bundle.join("Contents");
    let macos_dir = contents_dir.join("MacOS");
    let resources_dir = contents_dir.join("Resources");
    fs::create_dir_all(&macos_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&resources_dir).map_err(|e| e.to_string())?;

    let stage_exec = macos_dir.join(&exec_name);
    if selected.webview {
        crate::reader::bundle(&documents, &resources_dir)?;
    }
    let mut swift_sources = host_sources(&selected, &work_dir, ibc.is_some() || config.store);
    swift_sources.extend(launch_sources);
    swift_sources.extend(delivery_sources);
    let driver = swift_driver(&swift_triple, &sdk);
    let help = sdk_tool(
        "xcrun",
        &strings(&["--sdk", "macosx", "swiftc", "-help-hidden"]),
    )
    .map_err(|e| format!("query macOS Swift compiler: {e:?}"))?;
    let mut clipboard_args = Vec::new();
    let mut clipboard_links = Vec::new();
    if selected.archive_plan.clipboard_writer {
        exact_apple_tool::build::clipboard::attach(
            &work_dir,
            &sdk,
            &swift_triple,
            &work_dir,
            &mut clipboard_args,
            reuse_host.then_some(&mut clipboard_links),
        )
        .map_err(|e| format!("compile macOS clipboard adapter: {e:?}"))?;
        swift_sources.push(ws.join("apple/clipboard/ClipboardCommands.swift"));
    }
    let ctx = local::Build {
        out: &work_dir,
        cache: &work_dir,
        resources: &resources_dir,
        sdk: &sdk,
        sdk_name: "macosx",
        triple: &swift_triple,
        clipboard: selected.archive_plan.clipboard_writer,
    };
    let mut attach = || {
        if reuse_host {
            packages.attach_development(&ctx, &mut swift_sources)
        } else {
            packages.attach(&ctx, &mut swift_sources)
        }
    };
    let (archive, package_links) = match archive {
        Archive::Built(path) => (path, attach()?),
        Archive::Shared { core, links } => std::thread::scope(|scope| {
            let rust =
                scope.spawn(|| prebuilt::archive(&core, stage_root, &selected, &links, release));
            let swift = attach();
            let archive = rust.join().map_err(|_| "macOS archive build panicked")??;
            Ok::<_, String>((archive, swift?))
        })?,
    };
    let mut swift_args = driver.clone();
    swift_args.extend_from_slice(&clipboard_args);
    swift_args.extend(swift_imports(&work_dir));
    swift_args.extend(swift_job_flags(&work_dir, options.release, &help));
    if selected.captured.is_some_and(|c| c.shown) {
        swift_args.extend(strings(&["-D", "CAPTURED_SHOWN"]));
    }
    if reuse_host {
        swift_args.extend(strings(&["-module-name", "ExactHost"]));
        let object = reuse::host_object(&work_dir, &swift_args, &swift_sources)
            .map_err(|e| format!("compile macOS Swift development host: {e:?}"))?;
        if layers.is_some() {
            let copy = tempfile::NamedTempFile::new_in(&local_work).map_err(|e| e.to_string())?;
            fs::copy(&object, copy.path()).map_err(|e| e.to_string())?;
            copy.persist(local_work.join("ExactHost.o"))
                .map_err(|e| e.to_string())?;
        }
        swift_args = driver.clone();
        swift_args.push(object.display().to_string());
    } else {
        swift_args.extend(swift_sources.iter().map(|src| src.display().to_string()));
    }
    if options.release {
        // The separate object build must resolve each provider's imported SDKs.
        swift_args.extend(
            package_links
                .windows(2)
                .filter(|pair| matches!(pair[0].as_str(), "-I" | "-F"))
                .flatten()
                .cloned(),
        );
        // Keep Swift DWARF available to dsymutil until the linked app is stripped.
        let obj_dir = work_dir.join("obj");
        let _ = fs::remove_dir_all(&obj_dir);
        fs::create_dir_all(&obj_dir).map_err(|e| e.to_string())?;
        let swift_obj = obj_dir.join("host_swift.o");
        swift_args.extend(strings(&["-o", swift_obj.to_str().unwrap()]));
        run_swift(&swift_args, &work_dir)
            .map_err(|e| format!("compile macOS Swift release object: {e:?}"))?;
        swift_args = driver;
        swift_args.extend(clipboard_args);
        swift_args.push(swift_obj.display().to_string());
    }
    swift_args.extend(frameworks(&selected));
    swift_args.extend(strings(&["-Xlinker", "-dead_strip"]));
    if selected.worlds {
        swift_args.extend(strings(&[
            "-Xlinker",
            "-u",
            "-Xlinker",
            "_exact_snapshot_admits_canvas",
        ]));
    }
    if selected.origin {
        swift_args.extend(strings(&[
            "-Xlinker",
            "-u",
            "-Xlinker",
            "_exact_apple_origin_start",
        ]));
    }
    swift_args.extend(clipboard_links);
    swift_args.extend(package_links);
    swift_args.push(clock_o.display().to_string());
    swift_args.push(archive.display().to_string());
    if let Some(updates) = &update_archive {
        swift_args.push(updates.display().to_string());
    }
    if let Some(w_arc) = &world_archive {
        swift_args.push(w_arc.display().to_string());
    }
    swift_args.extend(strings(&["-o", stage_exec.to_str().unwrap()]));
    link_swift_product(&mut swift_args, &work_dir, &stage_exec, selected.worlds)
        .map_err(|e| format!("compile/link macOS Swift host: {e:?}"))?;

    drop(layers);
    let dsym_archive = if options.release {
        let digest_prefix = &plan_digest[..plan_digest.len().min(12)];
        let dsym_dir = stage_root.join(format!("{exec_name}-{digest_prefix}.app.dSYM"));
        let _ = fs::remove_dir_all(&dsym_dir);
        let dsym_out = Command::new("/usr/bin/dsymutil")
            .arg(&stage_exec)
            .arg("-o")
            .arg(&dsym_dir)
            .output()
            .map_err(|e| format!("invoke dsymutil: {e}"))?;
        if !dsym_out.status.success() || !dsym_dir.is_dir() {
            return Err(format!(
                "dsymutil failed ({}): {}",
                dsym_out.status,
                String::from_utf8_lossy(&dsym_out.stderr).trim()
            ));
        }
        let zip_path = stage_root.join(format!("{exec_name}-{digest_prefix}.dSYM.zip"));
        let _ = fs::remove_file(&zip_path);
        let ditto = Command::new("/usr/bin/ditto")
            .args(["-c", "-k", "--keepParent"])
            .arg(&dsym_dir)
            .arg(&zip_path)
            .output()
            .map_err(|e| format!("archive dSYM: {e}"))?;
        let _ = fs::remove_dir_all(&dsym_dir);
        if !ditto.status.success() {
            return Err(format!(
                "ditto dSYM archive failed ({}): {}",
                ditto.status,
                String::from_utf8_lossy(&ditto.stderr).trim()
            ));
        }
        // Strip both DWARF debugging symbols (`-S`) and local symbols (`-x`) after `dsymutil`
        // extracts the sidecar bundle, checking exit status (`P13`, `LLP 1258.002` D3).
        let strip = Command::new("/usr/bin/strip")
            .args(["-S", "-x", stage_exec.to_str().unwrap()])
            .output()
            .map_err(|e| format!("invoke strip: {e}"))?;
        if !strip.status.success() {
            return Err(format!(
                "strip -S -x failed ({}): {}",
                strip.status,
                String::from_utf8_lossy(&strip.stderr).trim()
            ));
        }
        Some(zip_path)
    } else {
        None
    };

    // 4. Write Resources (`plan.bin` or `origin.plan`, `vectors.bin`, `font-stacks.json`, `assets/`).
    if let Some(envelope) = origin_envelope {
        fs::write(resources_dir.join("origin.plan"), envelope).map_err(|e| e.to_string())?;
    } else {
        fs::write(resources_dir.join("plan.bin"), &plan_bytes).map_err(|e| e.to_string())?;
    }
    delivery::record(
        &resources_dir,
        delivery_json.as_deref(),
        "plan.bin",
        &plan_bytes,
        ibc.as_deref(),
        None,
    )
    .map_err(|e| format!("write Mac update manifest: {e:?}"))?;
    if let Some(bytes) = &ibc {
        fs::write(resources_dir.join("app.ibc"), bytes).map_err(|e| e.to_string())?;
    }
    if let Some(vec_bytes) = baked_vectors {
        fs::write(resources_dir.join("vectors.bin"), vec_bytes).map_err(|e| e.to_string())?;
    }
    if let Some(font_json) = font_stacks_json {
        fs::write(resources_dir.join("font-stacks.json"), font_json).map_err(|e| e.to_string())?;
    }
    let assets_src = app_dir.join("assets");
    if assets_src.is_dir() {
        copy_dir_recursive(&assets_src, &resources_dir.join("assets"))?;
    }
    resources.stage(&contents_dir)?;
    let has_bundled_fonts = selected.custom_fonts && resources_dir.join("assets/fonts").is_dir();
    let plist_xml = crate::plist::render_plan_permissions(
        &config,
        has_bundled_fonts,
        &plan,
        &packages.purposes,
        &packages.callbacks,
    )?;
    fs::write(contents_dir.join("Info.plist"), plist_xml).map_err(|e| e.to_string())?;

    let mut hardened_runtime = false;
    let signed = if !options.unsigned {
        let mut sign_cmd = Command::new("/usr/bin/codesign");
        let identity = options
            .signing_identity
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        exact_apple_tool::build::native_views::sign_frameworks(
            &contents_dir,
            identity.unwrap_or("-"),
            identity.is_some(),
        )?;
        if let Some(identity) = identity {
            sign_cmd.args([
                "--force",
                "--options",
                "runtime",
                "--timestamp",
                "--sign",
                identity,
            ]);
            if !packages.purposes.is_empty() {
                let entitlements = local_work.join("ModuleEntitlements.plist");
                fs::write(
                    &entitlements,
                    crate::plist::capture_entitlements(&packages.purposes),
                )
                .map_err(|e| e.to_string())?;
                sign_cmd.arg("--entitlements").arg(entitlements);
            }
            hardened_runtime = true;
        } else {
            sign_cmd.args(["--force", "--sign", "-"]);
        }
        package::checked(sign_cmd.arg(&stage_bundle), "codesign failed")?;
        true
    } else {
        false
    };

    if signed {
        package::verify(&stage_bundle)?;
    }
    if let Some(profile) = release.notary_profile {
        package::notarize(&stage_bundle, profile)?;
    }
    let executable_bytes = fs::metadata(&stage_exec).map_err(|e| e.to_string())?.len();
    let bundle_bytes = directory_bytes(&stage_bundle).map_err(|e| e.to_string())?;
    let mut product = MacosProduct {
        bundle: stage_bundle,
        executable: stage_exec,
        identifier: config.bundle_id,
        catalogue: selected.archive_plan.catalogue,
        piece: selected.archive_plan.piece,
        no_std: selected.no_std,
        signed,
        hardened_runtime,
        dsym_archive,
        executable_bytes,
        bundle_bytes,
        plan_digest,
    };
    let mut image = release
        .dmg
        .then(|| {
            package::stage_image(
                &product,
                stage_root,
                options.signing_identity.as_deref(),
                release.notary_profile,
            )
        })
        .transpose()?;
    let dest = out_dir.as_path();
    let mut artifacts = vec![(product.bundle.as_path(), dest)];
    if let Some(zip) = &product.dsym_archive {
        artifacts.push((zip, dest));
    }
    if let Some(pkg) = &image {
        artifacts.push((&pkg.dmg, dest));
    }
    if release.export_host_pack {
        artifacts.push((&pack_dir, dest));
    }
    let record;
    if let Some((cache, report)) = decision {
        record = compatibility::record(stage_root, report, "dedicated", &product.plan_digest)?;
        artifacts.push((&record, cache));
    }
    publish::publish(stage, &artifacts)?;
    product.bundle = out_dir.join(format!("{exec_name}.app"));
    product.executable = product.bundle.join("Contents/MacOS").join(exec_name);
    product.dsym_archive = product
        .dsym_archive
        .map(|zip| out_dir.join(zip.file_name().unwrap()));
    if let Some(package) = &mut image {
        package.dmg = out_dir.join(package.dmg.file_name().unwrap());
        package.dsym_archive.clone_from(&product.dsym_archive);
    }
    Ok((product, image))
}

/// Check whether `app_dir/app.json` declares any Metal `worlds`.
pub fn app_has_worlds(app_dir: &Path) -> Result<bool, String> {
    let manifest_path = app_dir.join("app.json");
    if !manifest_path.is_file() {
        return Ok(false);
    }
    let text = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
    let val: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| format!("parse {}: {e}", manifest_path.display()))?;
    Ok(val
        .get("worlds")
        .and_then(|w| w.as_object())
        .is_some_and(|obj| obj.values().any(|v| v.is_string())))
}

/// Compute the cache invalidation key for `ExactDevHost.app` (`LLP 1258.002` D2).
pub fn dev_host_cache_key(minimum_os: &str, swift_dir: &Path) -> Result<String, String> {
    let mut hash = Sha256::new();
    for field in [
        env!("CARGO_PKG_VERSION"),
        option_env!("EXACT_SOURCE_REVISION").unwrap_or_default(),
        minimum_os,
        macos_target_triple(),
    ] {
        hash.update(field);
        hash.update([0]);
    }
    crate::links::hash_shared_images(&mut hash);
    hash.update(crate::links_desktop::PICKER_VALUE);
    let apple = root().join("apple");
    for source in [
        "swift/Clock.c",
        "include/Clock.h",
        "include/Session.h",
        "transport/Carrier.h",
        "transport/Carrier.swift",
        "vectors/swift/VectorRecord.swift",
    ] {
        let path = apple.join(source);
        let bytes = fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    if swift_dir.is_dir() {
        let mut entries: Vec<PathBuf> = fs::read_dir(swift_dir)
            .map_err(|e| format!("read {}: {e}", swift_dir.display()))?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        entries.retain(|p| p.extension().is_some_and(|ext| ext == "swift"));
        entries.sort();
        for path in entries {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                hash.update(name);
                hash.update([0]);
            }
            hash.update(fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?);
            hash.update([0]);
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

/// Stage a fresh stamped candidate `.app` bundle (without clobbering any running generation)
/// for `app_dir` (`LLP 1258.002` D2). When `generation` is `Some(n)`, stamps into
/// `<cache_dir>/ExactDevHost.app.gen-<n>` using a private staging directory so
/// the previous running app and its bundle remain untouched until the new candidate launches.
/// When `generation` is `None`, stages atomically into `<cache_dir>/ExactDevHost.app`.
pub fn build_or_stamp_dev_host_generation(
    app_dir: &Path,
    cache_dir: &Path,
    generation: Option<u64>,
) -> Result<MacosProduct, String> {
    build_dev_generation_observing(app_dir, cache_dir, generation, None)
}

/// Stamp a development generation with the foreground launcher's input observer.
pub fn build_dev_generation_observing(
    app_dir: &Path,
    cache_dir: &Path,
    generation: Option<u64>,
    inputs: Option<&mut Vec<PathBuf>>,
) -> Result<MacosProduct, String> {
    if !cfg!(target_os = "macos") {
        return Err(
            "building a native macOS dev host requires macOS with the Xcode macOS SDK".into(),
        );
    }
    let app_dir = app_dir
        .canonicalize()
        .map_err(|e| format!("resolve {}: {e}", app_dir.display()))?;

    let config = MacosAppConfig::load(&app_dir)?;
    let compiled = compile_presented_app(&app_dir, inputs).map_err(|e| e.to_string())?;
    let plan = &compiled.plan;
    let origin_envelope = &compiled.origin_envelope;
    let (compatible, mut report) =
        compatibility::requirements(&compiled, &config, &app_dir, app_has_worlds(&app_dir)?);
    if !compatible {
        config.validate()?;
        let options = MacosBuildOptions {
            out_dir: Some(cache_dir.to_path_buf()),
            ..Default::default()
        };
        let documents = crate::reader::documents(plan, &app_dir, origin_envelope.is_some())?;
        let (product, _) = build_compiled(
            &app_dir,
            config,
            &options,
            compiled,
            &ReleaseOptions::default(),
            generation,
            documents,
            Some((cache_dir, report)),
        )?;
        return Ok(product);
    }

    let PresentedApp {
        plan, plan_bytes, ..
    } = compiled;
    let plan_digest = sha256_hex(&plan_bytes);
    fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    let ws = root();
    let swift_dir = ws.join("host/macos/swift");
    let (templates, work_dir, lock) = publish::template_workspace(&ws, cache_dir)?;
    let current = templates.join(".dynamic-template");
    let template_bundle = current.join("ExactDevHost.template.app");
    let template_exec = template_bundle.join("Contents/MacOS/ExactDevHost");
    // Prepare baked resources before mutating any destination bundle (`P13`).
    let baked_vectors = if selection::native(&plan, "Svg") {
        Some(exact_vector::bake(&plan).map_err(|e| format!("bake vectors.bin: {e}"))?)
    } else {
        None
    };
    let font_json = exact_core_link::serialize_custom_font_stacks(&plan);

    let name = match generation {
        Some(id) => format!("ExactDevHost.app.gen-{id}"),
        None => "ExactDevHost.app".to_owned(),
    };
    let target_bundle = cache_dir.join(&name);
    let prepare = || {
        let stage = package::private_stage(cache_dir, ".stage-dev-")?;
        let candidate_bundle = stage.path().join(&name);
        let binaries = candidate_bundle.join("Contents/MacOS");
        fs::create_dir_all(&binaries).map_err(|e| e.to_string())?;
        // Rust's macOS copy clones on APFS and falls back to a regular copy.
        fs::copy(&template_exec, binaries.join("ExactDevHost")).map_err(|e| e.to_string())?;
        let res_dir = candidate_bundle.join("Contents/Resources");
        fs::create_dir_all(&res_dir).map_err(|e| e.to_string())?;
        fs::write(res_dir.join("plan.bin"), &plan_bytes).map_err(|e| e.to_string())?;
        if let Some(vec_bytes) = &baked_vectors {
            fs::write(res_dir.join("vectors.bin"), vec_bytes).map_err(|e| e.to_string())?;
        }
        if let Some(json) = &font_json {
            fs::write(res_dir.join("font-stacks.json"), json).map_err(|e| e.to_string())?;
        }
        let assets_dst = res_dir.join("assets");
        copy_dir_recursive(&app_dir.join("assets"), &assets_dst)?;
        let mut stamped_cfg = config.clone();
        stamped_cfg.name = "ExactDevHost".to_owned();
        let has_bundled_fonts =
            exact_core_link::plan_uses_custom_fonts(&plan) && assets_dst.join("fonts").is_dir();
        let stamped_plist = render_plan_plist(&stamped_cfg, has_bundled_fonts, &plan)?;
        fs::write(candidate_bundle.join("Contents/Info.plist"), stamped_plist)
            .map_err(|e| e.to_string())?;
        package::checked(
            Command::new("/usr/bin/codesign")
                .args(["--force", "--sign", "-"])
                .arg(&candidate_bundle),
            "codesign failed on dev host",
        )?;
        Ok::<_, String>((stage, candidate_bundle))
    };
    // The candidate is private until both validation and signing pass.
    // Discard it if the template needs replacement.
    #[cfg(target_os = "macos")]
    let started = std::time::SystemTime::now();
    #[cfg(target_os = "macos")]
    let snapshot =
        |key: &str| compatibility::snapshot(&work_dir, &template_exec, &current, key, started);
    #[cfg(not(target_os = "macos"))]
    let snapshot = |_: &str| None::<(String, serde_json::Value)>;
    let valid = fs::read_to_string(current.join(".validated")).ok();
    let (host_key, cached, provisional) = std::thread::scope(|scope| {
        let pending = valid
            .as_ref()
            .filter(|_| template_exec.is_file())
            .map(|_| scope.spawn(prepare));
        let key = dev_host_cache_key(&config.minimum_os, &swift_dir)?;
        let cached = valid.and_then(|old| snapshot(&key).filter(|(now, _)| *now == old));
        let staged = pending
            .map(|job| job.join())
            .transpose()
            .map_err(|_| "Mac staging panicked")?;
        Ok::<_, String>((key, cached, staged))
    })?;
    let (manifest, mismatch) = if let Some((_, manifest)) = cached {
        report["validation"] = "snapshot".into();
        (manifest, None)
    } else {
        report["validation"] = "full".into();
        let (archive, manifest) = std::thread::scope(|scope| {
            let native = scope.spawn(|| compatibility::manifest(&host_key, &report));
            #[cfg(target_os = "macos")]
            compatibility::prepare_archive(&work_dir, &current, &ws)?;
            let archive = build_target_dynamic_core_archive(
                &work_dir,
                macos_target_triple(),
                Some(&config.minimum_os),
            )
            .map_err(|e| format!("build dynamic macOS core archive: {e:?}"))?;
            let mut manifest = native
                .join()
                .map_err(|_| "macOS toolchain check panicked")??;
            let path = archive.strip_prefix(&work_dir).map_err(|e| e.to_string())?;
            manifest["archive_path"] = serde_json::json!(path);
            manifest["archive"] = prebuilt::digest(&archive)?.into();
            Ok::<_, String>((archive, manifest))
        })?;
        let mismatch =
            compatibility::mismatch(&current, &template_exec, &manifest).map(str::to_owned);
        if let Some(reason) = mismatch.as_deref() {
            report["reason"] = reason.into();
            let dynamic_selected = select::dynamic_dev_selection(&config.minimum_os);
            let (scene_h, scene_swift) = scene_headers(true, true, true, true, true, false);
            fs::write(work_dir.join("Scene.h"), scene_h).map_err(|e| e.to_string())?;
            fs::write(work_dir.join("Scene.swift"), scene_swift).map_err(|e| e.to_string())?;
            fs::write(work_dir.join("ShadowWire.swift"), exact_scene::SHADOW_SWIFT)
                .map_err(|e| e.to_string())?;
            fs::copy(
                ws.join("apple/transport/Carrier.h"),
                work_dir.join("Carrier.h"),
            )
            .map_err(|e| e.to_string())?;
            let (links_h, links_swift) = emit_links(&dynamic_selected);
            fs::write(work_dir.join("Links.h"), links_h).map_err(|e| e.to_string())?;
            fs::write(work_dir.join("Links.swift"), links_swift).map_err(|e| e.to_string())?;
            fs::write(
            work_dir.join("Bridge.h"),
            "#pragma once\n#define NATIVE_HINTS 1\n#define SCENE_ADMISSION 1\n#define IMAGES 1\n#define VECTORS 1\n#include \"Session.h\"\n#include \"Clock.h\"\n#include \"Links.h\"\n",
        )
        .map_err(|e| e.to_string())?;
            let (sdk, swift_triple, clock_o) = compile_clock(&work_dir, &config.minimum_os, false)?;
            let stage = package::private_stage(&templates, ".stage-dev-")?;
            let staged = stage.path().join(".dynamic-template");
            let stage_app = staged.join("ExactDevHost.template.app");
            let stage_macos = stage_app.join("Contents/MacOS");
            fs::create_dir_all(&stage_macos).map_err(|e| e.to_string())?;
            let stage_exec = stage_macos.join("ExactDevHost");
            let mut args = swift_driver(&swift_triple, &sdk);
            args.extend(swift_imports(&work_dir));
            args.extend(strings(&[
                "-Onone",
                "-D",
                "DEVELOPMENT",
                "-D",
                "CAPTURED_SHOWN",
            ]));
            args.extend(frameworks(&dynamic_selected));
            args.extend(
                host_sources(&dynamic_selected, &work_dir, false)
                    .iter()
                    .map(|p| p.display().to_string()),
            );
            args.push(clock_o.display().to_string());
            args.push(archive.display().to_string());
            args.extend(strings(&["-o", stage_exec.to_str().unwrap()]));
            run_swift(&args, &work_dir).map_err(|e| format!("compile macOS dev host: {e:?}"))?;

            compatibility::seal(&staged, &stage_exec, &manifest)?;
            publish::publish(stage, &[(&staged, &templates)])?;
        }
        if let Some((key, _)) = snapshot(&host_key) {
            let _ = fs::write(current.join(".validated"), key);
        }
        (manifest, mismatch)
    };
    report["manifest"] = manifest;

    let (stage, candidate_bundle) = match provisional {
        Some(result) if mismatch.is_none() => result?,
        _ => prepare()?,
    };
    let executable = "Contents/MacOS/ExactDevHost";
    let executable_bytes = fs::metadata(candidate_bundle.join(executable))
        .map_err(|e| e.to_string())?
        .len();
    let bundle_bytes = directory_bytes(&candidate_bundle).map_err(|e| e.to_string())?;
    let action = if mismatch.is_none() {
        "reused"
    } else {
        "rebuilt"
    };
    let record = compatibility::record(stage.path(), report, action, &plan_digest)?;
    publish::publish(
        stage,
        &[(&candidate_bundle, cache_dir), (&record, cache_dir)],
    )?;
    drop(lock);
    let host_exec = target_bundle.join(executable);
    Ok(MacosProduct {
        bundle: target_bundle,
        executable: host_exec,
        identifier: config.bundle_id,
        catalogue: "rust-vectors-admission-images".to_owned(),
        piece: "inputs".to_owned(),
        no_std: false,
        signed: true,
        hardened_runtime: false,
        dsym_archive: None,
        executable_bytes,
        bundle_bytes,
        plan_digest,
    })
}

/// Build or reuse a cached stampable dynamic-core macOS dev host (`LLP 1252` D1.3, `LLP 1258.002` D2),
/// then stamp `plan.bin`, `vectors.bin`, `font-stacks.json`, and `assets/` atomically into
/// `<cache_dir>/ExactDevHost.app`.
pub fn build_or_stamp_dev_host(app_dir: &Path, cache_dir: &Path) -> Result<MacosProduct, String> {
    build_or_stamp_dev_host_generation(app_dir, cache_dir, None)
}

/// Expose the underlying Cargo command line for unit tests verifying single-archive selection.
pub fn preview_recipe_args(
    plan: &Plan,
    config: &MacosAppConfig,
    release: bool,
) -> Result<(SelectedPlan, Vec<String>), String> {
    let selected = select_for_plan(plan, config, release);
    let args = core_archive_recipe("out", &selected.archive_plan, Some("links.rs"))
        .map_err(|e| format!("{e:?}"))?;
    Ok((selected, args))
}
