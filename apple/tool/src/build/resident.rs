//! Stamp one cached host from a private copy of the app.
use super::*;
use publication::Output;
pub use publication::Publication;
pub struct Resident;
impl Resident {
    pub fn app_sources(bytes: &[u8]) -> Result<Vec<String>> {
        crate::selection::app_sources(bytes)
    }
    pub fn check(session: &str, app: &Path) -> Result<()> {
        let valid = session
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if session.is_empty() || session.len() > 40 || !valid {
            return Err("session id needs 1..40 ASCII letters, digits or hyphens".into());
        }
        fs::metadata(app.join("app.contract")).map_err(|e| e.to_string())?;
        reject_swift(app, app)
    }
    pub fn preflight(session: &str, app: &Path) -> Result<Option<PathBuf>> {
        Self::preflight_plan(session, app).map(|(_, worker)| worker)
    }
    /// The interactive simulator host has neither a socket client to answer requests
    /// nor a network transport (LLP 1199 D3).
    pub fn preflight_interactive(session: &str, app: &Path) -> Result<()> {
        let (plan, worker) = Self::preflight_plan(session, app)?;
        if worker.is_some() {
            return Err(Failure::environment(
                "interactive iOS mode does not yet host app-source carriers; run `exact open ios /` for a deterministic carrier session",
            ));
        }
        if let Some(fetch) = plan.fetches.iter().next() {
            let name = plan.str(plan.source(fetch.source).name);
            return Err(Failure::environment(format!(
                "The interactive iOS simulator host cannot send requests for HTTP source `{name}`. Build a standalone app with `exact-apple-tool build simulator --app ./app.contract development`."
            )));
        }
        Ok(())
    }
    fn preflight_plan(session: &str, app: &Path) -> Result<(exact_plan::Plan, Option<PathBuf>)> {
        Self::check(session, app)?;
        let manifest = contract::Manifest::read(app)?;
        let id = manifest.id;
        if !id.split('.').all(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }) {
            return Err("open ios: invalid app.id; repair ASCII labels in app.json".into());
        }
        let (plan, map) = origin::compile(
            &app.join("app.contract"),
            origin::Target::Resident,
            |errors| contract::format_compile_errors(&errors).into(),
        )?;
        haptics::Patterns::for_plan(app, &manifest.json, &plan)?;
        let mut admission = Admission::default();
        let canvas = crate::selection::resident_canvas(&plan, app, None)?;
        inspect(&plan, &map, app, canvas, &mut admission);
        let names = Self::app_sources(&plan.encode())?;
        let worker = if names.is_empty() {
            None
        } else {
            crate::raise_open_file_limit();
            match exact_engine_carrier::built(app) {
                Ok(worker) => Some(worker),
                Err(error) => {
                    let message = format!(
                        "open ios {id}: app sources {} need a data carrier. {error}",
                        names.join(", ")
                    );
                    admission.push(message.clone().into(), message);
                    None
                }
            }
        };
        admission.finish()?;
        Ok((plan, worker))
    }
    pub fn launch(session: &str, out: &Path, app: &Path) -> Result<Publication> {
        Self::launch_with(session, out, app, |_| Ok(()))
    }
    pub fn launch_with(
        session: &str,
        out: &Path,
        app: &Path,
        stage: impl FnMut(&str) -> Result<()>,
    ) -> Result<Publication> {
        Self::check(session, app)?;
        let output = Output::claim(out)?;
        let source = out.join("source/app.contract");
        if source.parent().unwrap().exists() {
            fs::remove_dir_all(source.parent().unwrap()).map_err(|e| e.to_string())?;
        }
        copy(app, source.parent().unwrap())?;
        prebuilt::stamp_with(session, || Ok(output), &source, app, stage, None, None)
    }
}
pub(super) fn copy(from: &Path, to: &Path) -> Result<()> {
    copy_dir(from, to, true)
}

pub(super) fn copy_dir(from: &Path, to: &Path, skip_exact: bool) -> Result<()> {
    let canonical_from = fs::canonicalize(from).map_err(|e| e.to_string())?;
    let resolved_to = resolve_path(to)?;
    if let Ok(rel) = resolved_to.strip_prefix(&canonical_from) {
        let under_exact = skip_exact
            && rel
                .components()
                .next()
                .is_some_and(|component| component.as_os_str() == ".exact");
        if !under_exact {
            return Err(
                "cannot copy a directory into itself; choose an output directory outside the source"
                    .into(),
            );
        }
    }
    copy_entries(from, to, skip_exact)
}

fn resolve_path(path: &Path) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path)
    };
    let mut resolved = PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::Prefix(prefix) => resolved.push(prefix.as_os_str()),
            std::path::Component::RootDir => resolved.push(component.as_os_str()),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if resolved.exists() {
                    resolved = fs::canonicalize(&resolved).map_err(|e| e.to_string())?;
                }
                resolved.pop();
            }
            std::path::Component::Normal(part) => {
                resolved.push(part);
                if resolved.exists() {
                    resolved = fs::canonicalize(&resolved).map_err(|e| e.to_string())?;
                }
            }
        }
    }
    Ok(resolved)
}

fn copy_entries(from: &Path, to: &Path, skip_exact: bool) -> Result<()> {
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(from).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        if skip_exact && name == ".exact" {
            continue;
        }
        let path = entry.path();
        let target = to.join(&name);
        if file_type.is_dir() {
            copy_entries(&path, &target, skip_exact)?;
        } else if file_type.is_file() {
            fs::copy(&path, &target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
fn reject_swift(app: &Path, directory: &Path) -> Result<()> {
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("app input is not UTF-8")?;
        if name.starts_with('.') || ["target", "node_modules"].contains(&name) {
            continue;
        }
        if path.is_symlink() {
            continue;
        }
        if path.is_dir() {
            reject_swift(app, &path)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("swift") {
            return Err(format!("prebuilt iOS development host cannot load app-owned Swift `{}`; supply a native development extension or remove that input", path.strip_prefix(app).map_err(|e| e.to_string())?.display()).into());
        }
    }
    Ok(())
}

#[derive(Default)]
struct Admission(Vec<(Failure, exact_diag::Diagnostic)>);

impl Admission {
    fn push(&mut self, original: Failure, located: String) {
        self.0.push((
            original,
            crate::failure::check_failed(located, &["exact", "open", "ios", "/"]),
        ));
    }

    fn finish(mut self) -> Result<()> {
        match self.0.len() {
            0 => Ok(()),
            1 => Err(self.0.pop().unwrap().0),
            _ => Err(Failure::Admission(
                self.0.into_iter().map(|(_, record)| record).collect(),
            )),
        }
    }
}

/// Run every plan admission check before selecting or linking a resident host.
pub(super) fn admit(
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    source_app: &Path,
    data_app: &Path,
    worker_target: Option<&Path>,
) -> Result<(crate::selection::CanvasSelection, Vec<u8>)> {
    let mut admission = Admission::default();
    let canvas = crate::selection::resident_canvas(plan, data_app, worker_target)?;
    let qualified = inspect(plan, map, source_app, canvas, &mut admission);
    admission.finish()?;
    Ok(qualified)
}

fn inspect(
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    source_app: &Path,
    mut canvas: crate::selection::CanvasSelection,
    admission: &mut Admission,
) -> (crate::selection::CanvasSelection, Vec<u8>) {
    let located = |node, finding: &str| {
        let message = finding.replace('\n', " ");
        if let Some((file, (start, _))) = map.node(node) {
            let file = file.strip_prefix(source_app).unwrap_or(file);
            format!("{}:{}:{}: {message}", file.display(), start.line, start.col)
        } else {
            message
        }
    };
    if let Err(error) = crate::admit::product_menus(plan) {
        let message = error.to_string();
        admission.push(error, message);
    }
    for refusal in crate::selection::kind_refusals(plan, true) {
        let message = refusal.message();
        for node in refusal.nodes {
            let error = Failure::finding(&message, &["exact", "check", "ios"]);
            admission.push(error, located(node.0 as usize, &message));
        }
    }
    let command = sharing::command_refusal(plan, !canvas.drawers.is_empty(), false);
    let placement = exact_apple_stamp::classify::unlinked_list_placement(plan);
    let wake = exact_apple_stamp::classify::unlinked_wakelock(plan);
    let audio = exact_apple_stamp::classify::unlinked_audio(plan);
    let orientation = exact_apple_stamp::classify::unlinked_orientationlock(plan);
    let delivery = exact_apple_stamp::classify::unlinked_delivery(plan);
    for (_, message) in [command, placement, wake, orientation, audio, delivery]
        .into_iter()
        .flatten()
    {
        admission.push(message.into(), message.into());
    }
    if button_metrics::sized(plan) {
        let message = button_metrics::UNSUPPORTED;
        admission.push(message.into(), message.into());
    }
    if swift_hooks::needs_gesture_bridge(plan) {
        let message = "Gesture programs, drag handles and reorder lists require a per-app iOS gesture bridge. Build a standalone app with `exact-apple-tool build simulator core --app <path/to/app.contract>`.";
        admission.push(
            Failure::finding(message, &["exact", "open", "ios", "/"]),
            message.into(),
        );
    }
    let styles =
        crate::selection::style_refusals_for_product(plan, false, !canvas.drawers.is_empty());
    for (node, name) in styles {
        let original = format!(
            "UIKit cannot present {:?}; remove those styles or add their scene and applier translation",
            [(node, name)]
        );
        let message = format!(
            "UIKit cannot present {name} on plan node {node}; remove the style or add its scene and applier translation"
        );
        admission.push(original.into(), located(node as usize, &message));
    }
    let canvas_original = canvas.single_refusal.take();
    for (node, message) in std::mem::take(&mut canvas.refusals) {
        let original = Failure::finding(
            canvas_original.as_deref().unwrap_or(&message),
            &["exact", "open", "ios", "/"],
        );
        admission.push(original, located(node, &message));
    }
    if !canvas.drawers.is_empty() {
        for (node, row) in plan.nodes.iter().enumerate() {
            if row.node_type == exact_schema::NodeType::Svg as u8 {
                let message =
                    "this Canvas 2D catalogue has no Svg companion; separate those compositions";
                admission.push(
                    message.into(),
                    located(node, &format!("{message} (plan node {node})")),
                );
            }
        }
        if exact_core_link::plan_uses_material(plan) {
            let message =
                "plans combining Canvas and native glass/materials are not yet supported on Apple";
            admission.push(message.into(), message.into());
        }
        if exact_core_link::plan_uses_video(plan) {
            let message = "plans combining Canvas and <video> are not yet supported on Apple";
            admission.push(message.into(), message.into());
        }
        if exact_core_link::plan_uses_native_tab_bar(plan) {
            let message =
                "plans combining Canvas and native UITabBarController are not yet supported on Apple";
            admission.push(message.into(), message.into());
        }
        if exact_core_link::plan_uses_refresh(plan) {
            let message =
                "plans combining Canvas and pull-to-refresh are not yet supported on Apple";
            admission.push(message.into(), message.into());
        }
    }
    let vector = exact_apple_stamp::vectors::bake(plan).unwrap_or_else(|error| {
        let message = format!("SVG bake refused: {error}");
        admission.push(error.into(), message);
        Vec::new()
    });
    (canvas, vector)
}

#[cfg(test)]
#[path = "resident_tests.rs"]
mod tests;
