use super::*;

#[cfg_attr(test, derive(Default))]
pub(super) struct CanvasProduct {
    pub archive: PathBuf,
    pub rust_flags: String,
    pub rust_features: String,
    pub drawers: Vec<String>,
    pub fixture: bool,
    pub images: bool,
    pub clock: bool,
    pub field_events: bool,
    pub secure_field: bool,
    pub field_change: bool,
    pub field_submit: bool,
    pub field_keys: bool,
    pub hover: bool,
    pub accessibility_hidden: bool,
    pub status_announcements: bool,
    pub authored_inert: bool,
    pub prompt_fields: bool,
}

impl CanvasProduct {
    pub(super) fn emit_clock(&self, header: &mut String, swift: &mut String) {
        if self.clock {
            *header += "bool exact_canvas_deadline(void *, double, double *, double *, ExactArmedDeadline **);\n";
            *header +=
                "bool exact_canvas_wake(void *, const ExactArmedDeadline *, double, bool *);\n";
            *swift += "let exact_session_deadline = exact_canvas_deadline\nlet exact_session_wake = exact_canvas_wake\n";
        }
    }

    pub(super) fn swift_input_flags(&self) -> impl Iterator<Item = String> {
        [
            (self.field_events, "CANVAS_FIELD_EVENTS"),
            (self.clock, "CAPTURED_CLOCK"),
        ]
        .into_iter()
        .filter(|(selected, _)| *selected)
        .flat_map(|(_, flag)| strings(&["-D", flag]))
    }

    pub(super) fn resident_swift_defines(&self, kind: ResidentKind) -> Vec<String> {
        let mut args: Vec<String> = prebuilt::Recipe::new(kind).swift_defines().collect();
        args.extend(strings(&["-D", "FIELD_POLICY", "-D", "FIELD_INPUT"]));
        for (needed, flag) in [
            (self.accessibility_hidden, "ACCESSIBILITY_HIDDEN"),
            (self.status_announcements, "STATUS_ANNOUNCEMENTS"),
            (self.authored_inert, "AUTHORED_INERT"),
            (self.prompt_fields, "PROMPT_FIELDS"),
            (self.field_keys, "FIELD_KEYS"),
            (self.hover, "HOVER"),
        ] {
            if needed {
                args.extend(strings(&["-D", flag]));
            }
        }
        if self.images {
            args.extend(strings(&["-D", "IMAGES", "-D", "IMAGE_CONTROL_HIT"]));
        }
        args
    }
}

#[derive(Clone, Copy)]
struct Configuration {
    images: bool,
    field_events: bool,
    secure_field: bool,
    field_change: bool,
    field_submit: bool,
    field_keys: bool,
    hover: bool,
    accessibility_hidden: bool,
    status_announcements: bool,
    authored_inert: bool,
    prompt_fields: bool,
    seek_clock: bool,
    markdown: bool,
}

impl Configuration {
    fn for_plan(plan: &exact_plan::Plan) -> Self {
        use exact_plan::EventKind::{Blur, Change, Focus, Hover};
        let field_handles = |event| crate::selection::field_handles(plan, event);
        let field_change = field_handles(Change);
        let field_submit = crate::selection::field_submit(plan);
        let field_keys = crate::selection::window_keys(plan);
        let hover = plan.handlers.iter().any(|handler| handler.event == Hover);
        let image_load = super::images::plan_uses_image_load(plan);
        let field_events = field_change
            || field_submit
            || field_keys
            || crate::selection::separator_keys(plan)
            || hover
            || image_load
            || field_handles(Blur)
            || field_handles(Focus);
        Self {
            images: crate::selection::native(plan, "Image"),
            field_events,
            secure_field: crate::selection::secure_field_text(plan),
            field_change,
            field_submit,
            field_keys,
            hover,
            accessibility_hidden: crate::selection::accessibility_hidden(plan),
            status_announcements: crate::selection::status_announcements(plan),
            authored_inert: prebuilt::authored_inert(plan),
            prompt_fields: crate::selection::prompt_fields(plan),
            seek_clock: crate::selection::clock(plan),
            markdown: crate::selection::markdown_labels(plan),
        }
    }

    fn rust_flags(self, host: Host, development: bool) -> String {
        let markdown = self.markdown || matches!(host, Host::Resident(_));
        let mut flags = prebuilt::Recipe::new(host.kind()).rust_flags(development, markdown);
        flags.pop();
        for (selected, flag) in [
            (self.images, "exact_canvas_images"),
            (self.field_events, "exact_canvas_field_events"),
            (self.field_keys, "exact_key_routes"),
            (self.seek_clock, "exact_canvas_seek"),
        ] {
            if selected {
                flags.push_str(&format!(",'--cfg','{flag}'"));
            }
        }
        flags.push(']');
        flags
    }
}

#[derive(Clone, Copy)]
pub(super) enum Host {
    Standalone { ibex_carrier: bool },
    Resident(ResidentKind),
}

impl Host {
    fn kind(self) -> ResidentKind {
        match self {
            Self::Standalone { .. } => ResidentKind::Canvas,
            Self::Resident(kind) => kind,
        }
    }
}

pub(super) fn prepare(
    app: &Path,
    out: &Path,
    options: Options,
    drawers: Vec<String>,
    host: Host,
    has_undrawn: bool,
    plan: &exact_plan::Plan,
) -> Result<CanvasProduct> {
    let Options {
        simulator,
        development,
        ..
    } = options;
    let configuration = Configuration::for_plan(plan);
    let (manifest, features) = write_shim(app, out, host, has_undrawn)?;
    let target = catalogue::target(simulator);
    let flags = configuration.rust_flags(host, development);
    // The hourly guard owns one compiler directory per row. Outside the tier,
    // keep the worktree's Cargo cache for repeated local Canvas builds.
    let target_dir = std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET")
        .map(|target| PathBuf::from(target).join("rust-canvas-product"))
        .or_else(|| {
            std::env::var_os("EXACT_HOURLY_PRODUCTS")
                .map(|products| PathBuf::from(products).with_file_name("rust-canvas-product"))
        })
        .unwrap_or_else(|| product_directory("rust-canvas-product"));
    fs::create_dir_all(&target_dir).map_err(|error| error.to_string())?;
    let build_lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(target_dir.join("archive.lock"))
        .map_err(|error| error.to_string())?;
    // Cargo releases its target lock before the caller can copy the named archive.
    build_lock
        .lock()
        .map_err(|error| format!("lock the Canvas archive: {error}"))?;
    let mut args = cargo_args(
        &["build", "--message-format=json-render-diagnostics"],
        target,
        &target_dir,
        &manifest,
        &flags,
    )?;
    let workspace = root();
    let cargo = catalogue::device_cargo(&workspace, &target_dir, &mut args)?;
    let output = catalogue::run_recipe_command(&workspace, cargo, "cargo", &args)?;
    let archive = out.join("libexact_canvas_product.a");
    fs::copy(product_archive(&output, &manifest)?, &archive)
        .map_err(|e| format!("stage the Canvas product archive: {e}"))?;
    Ok(CanvasProduct {
        archive,
        rust_flags: flags,
        rust_features: features.join(" "),
        drawers,
        images: configuration.images,
        clock: configuration.seek_clock,
        field_events: configuration.field_events,
        secure_field: configuration.secure_field,
        field_change: configuration.field_change,
        field_submit: configuration.field_submit,
        field_keys: configuration.field_keys,
        hover: configuration.hover,
        accessibility_hidden: configuration.accessibility_hidden,
        status_announcements: configuration.status_announcements,
        authored_inert: configuration.authored_inert,
        prompt_fields: configuration.prompt_fields,
        fixture: contract::Manifest::read(app)?.id == "org.exact.resident-canvas",
    })
}

fn write_shim(
    app: &Path,
    out: &Path,
    host: Host,
    has_undrawn: bool,
) -> Result<(PathBuf, &'static [&'static str])> {
    let workspace = root();
    let (data, package, source) = exact_engine_carrier::drawing_module(app)?;
    let patches = exact_engine_carrier::patches(
        &fs::read_to_string(workspace.join("Cargo.toml")).map_err(|e| e.to_string())?,
        &workspace,
    )?;
    let shim = out.join("canvas-link");
    fs::create_dir_all(&shim).map_err(|e| e.to_string())?;
    let session_features: &[_] = match host {
        Host::Standalone { ibex_carrier: true } => &["canvas-draw", "ibex-carrier"],
        _ => &["canvas-draw"],
    };
    let features: &[_] = if host.kind().calls() {
        &["canvas-draw", "app-calls"]
    } else {
        &["canvas-draw"]
    };
    let manifest = format!(
        "[package]\nname = \"exact-canvas-product\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\
         [lib]\npath = \"link.rs\"\ncrate-type = [\"staticlib\"]\n\
         [dependencies]\napp-data = {{ path = {data:?}, package = {package:?} }}\n\
         exact-apple-session = {{ path = {:?}, features = {session_features:?} }}\n\
         exact-apple-development = {{ path = {:?}, features = {features:?} }}\n\
         exact-engine-api = {{ path = {:?} }}\n\
         [workspace]\n\n{patches}",
        workspace.join("apple"),
        workspace.join("apple/development"),
        workspace.join("engine/api"),
    );
    fs::write(shim.join("Cargo.toml"), manifest).map_err(|e| e.to_string())?;
    fs::copy(workspace.join("Cargo.lock"), shim.join("Cargo.lock")).map_err(|e| e.to_string())?;
    fs::write(
        shim.join("link.rs"),
        format!(
            r#"
extern crate exact_apple_development;
use std::ffi::c_void;
use exact_apple_session::StyledMeasure;
use exact_engine_api::Viewport;
#[no_mangle]
pub unsafe extern "C" fn exact_host_canvas_session(
    bytes: *const u8, len: usize, id: u64, width: f32, height: f32, font: f32,
    measure: StyledMeasure, links: *mut c_void, scale: f64, wake: usize,
    signal: extern "C" fn(usize), release: extern "C" fn(usize),
) -> *mut c_void {{
    exact_apple_session::canvas::create(
        || app_data::{source}, (bytes, len), id, Viewport {{ width, height, font }},
        measure, links, scale, (wake, signal, release), {has_undrawn},
    )
}}
"#,
        ),
    )
    .map_err(|e| e.to_string())?;
    shim.join("Cargo.toml")
        .canonicalize()
        .map(|manifest| (manifest, features))
        .map_err(|e| e.to_string().into())
}

fn cargo_args(
    command: &[&str],
    target: &str,
    target_dir: &Path,
    manifest: &Path,
    flags: &str,
) -> Result<Vec<String>> {
    let mut args = strings(command);
    args.extend(strings(&[
        "--offline",
        "--release",
        "--lib",
        "--target",
        target,
        "--target-dir",
        target_dir
            .to_str()
            .ok_or("canvas build output path is not UTF-8")?,
        "--manifest-path",
        manifest
            .to_str()
            .ok_or("canvas manifest path is not UTF-8")?,
        "--config",
        catalogue::RELEASE_CONFIG,
        "--config",
        &format!("build.rustflags={flags}"),
    ]));
    Ok(args)
}

#[cfg(all(test, target_os = "macos"))]
impl Options {
    pub(crate) fn canvas_archive_build(
        self,
        app: &Path,
        out: &Path,
        target_dir: &Path,
        plan: &exact_plan::Plan,
        target: &str,
    ) -> Result<std::process::Command> {
        let kind = ResidentKind::for_plan(&plan.encode(), true)?;
        let (manifest, _) = write_shim(app, out, Host::Resident(kind), false)?;
        let flags =
            Configuration::for_plan(plan).rust_flags(Host::Resident(kind), self.development);
        let workspace = root();
        let mut args = cargo_args(&["build"], target, target_dir, &manifest, &flags)?;
        let mut command = catalogue::device_cargo(&workspace, target_dir, &mut args)?;
        command.current_dir(workspace).args(args);
        Ok(command)
    }
}

#[doc(hidden)]
pub fn typecheck_caltrain_canvas_inputs(compiler: &Path) -> Result<()> {
    let app = root().join("apps/caltrain");
    let (plan, map) = contract::compile_path_mapped(&app.join("app.contract"))
        .map_err(|error| Failure::Compile(Box::new(error)))?;
    let (canvas, _) = resident::admit(&plan, &map, &app, &app, Some(compiler))?;
    let kind = ResidentKind::for_plan(&plan.encode(), !canvas.drawers.is_empty())?;
    let configuration = Configuration::for_plan(&plan);
    if !kind.draws() || !configuration.seek_clock {
        return Err("Caltrain type-check requires its Canvas field and deadline selection".into());
    }
    let (manifest, _) = write_shim(&app, compiler, Host::Resident(kind), canvas.has_undrawn)?;
    let clockless = Configuration {
        seek_clock: false,
        ..configuration
    };
    let mut failures = Vec::new();
    for (name, case) in [("clockless", clockless), ("seek clock", configuration)] {
        let mut args = cargo_args(
            &["check"],
            catalogue::target(true),
            compiler,
            &manifest,
            &case.rust_flags(Host::Resident(kind), true),
        )?;
        let workspace = root();
        let cargo = catalogue::device_cargo(&workspace, compiler, &mut args)?;
        match catalogue::run_recipe_command(&workspace, cargo, "cargo", &args) {
            Ok(_) => eprintln!("Caltrain {name} type-check passed"),
            Err(error) => failures.push(format!("Caltrain {name}: {error}")),
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

fn product_archive(output: &str, manifest: &Path) -> Result<PathBuf> {
    let mut archives = output
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|row| {
            row["reason"] == "compiler-artifact"
                && row["manifest_path"].as_str().map(Path::new) == Some(manifest)
                && row["target"]["crate_types"]
                    .as_array()
                    .is_some_and(|types| types.iter().any(|kind| kind == "staticlib"))
        })
        .filter_map(|row| {
            row["filenames"]
                .as_array()?
                .iter()
                .filter_map(|path| path.as_str())
                .map(Path::new)
                .find(|path| path.extension().is_some_and(|ext| ext == "a"))
                .map(Path::to_path_buf)
        });
    let archive = archives.next().ok_or(
        "Cargo did not report the Canvas product archive; rebuild the app's Canvas data crate",
    )?;
    if archives.next().is_some() {
        return Err(
            "Cargo reported more than one Canvas product archive; check the generated link crate"
                .into(),
        );
    }
    Ok(archive)
}

/// The recorder owns the command discriminants imported by Swift.
pub(super) fn header() -> String {
    let mut c = String::new();
    for op in crate::recorded_canvas::replay::REPLAY {
        c += &format!("#define ExactCanvas{} {}u\n", op.name(), *op as u32);
    }
    c
}

#[cfg(test)]
#[path = "canvas_tests.rs"]
mod tests;
