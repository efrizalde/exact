//! Target admission for the exact declaration recorded by the compiler.

use crate::{
    plan_digest, resolve,
    sources::{name_error, Sources},
    CompileError, Origin, SourceMap,
};
use contract_syntax::Span;
use exact_plan::{Opcode, Plan, StrId};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Targets accepted by the Contract build command.
pub const MODULE_TARGETS: &[&str] = &["ios", "macos", "tvos", "android", "web", "linux", "windows"];

fn reached(plan: &Plan) -> impl Iterator<Item = (&str, &str, &str, &str)> {
    plan.modules.iter().filter_map(|row| {
        // Legacy declarations can set substitutes, but cannot set this request mode.
        let schema = plan.str(row.request).strip_prefix("schema:")?;
        let (slice, digest) = schema.split_once(':')?;
        let name = plan.sources[row.source.0 as usize].name;
        Some((plan.str(row.package), plan.str(name), slice, digest))
    })
}

/// Sorted, deduplicated package and slice identities used by a plan.
pub fn reached_module_slices(plan: &Plan) -> Vec<(String, String)> {
    reached(plan)
        .map(|(pkg, _, slice, _)| (pkg.into(), slice.into()))
        .chain(plan.views.iter().filter_map(|view| {
            let pkg = plan.str(view.package);
            pkg.starts_with("local/")
                .then(|| (pkg.into(), "core".into()))
        }))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

impl SourceMap {
    /// Project only the settings required by the compiled slices and their web target.
    pub fn web_module_config(&self, plan: &Plan, package: &str) -> Result<Option<Value>, String> {
        let (manifest, _) = self
            .admitted_manifest()
            .ok_or("missing admitted manifest")?;
        let mut settings = manifest.json["packages"][package].get("web").cloned();
        let Some(config) = manifest.json["config"][package].as_object() else {
            return Ok(settings);
        };
        let mut declarations = BTreeMap::<_, BTreeSet<_>>::new();
        for (pkg, _, slice, digest) in reached(plan) {
            if pkg == package {
                declarations.entry(digest).or_default().insert(slice);
            }
        }
        for (digest, slices) in declarations {
            let text = declaration_text(self.parts().1, digest)
                .ok_or_else(|| format!("Cannot read the compiled declaration for {package}"))?;
            let schema: crate::preflight::ModuleRequirements =
                serde_json::from_str(text).map_err(|e| e.to_string())?;
            for key in schema.web_config_keys(&slices) {
                let value = config
                    .get(key)
                    .ok_or_else(|| format!("Set {key} for {package}"))?;
                settings.get_or_insert_with(|| json!({}))[key] = value.clone();
            }
        }
        Ok(settings)
    }
}

type Location = (PathBuf, [u32; 3]);

fn module_use(sources: &Sources, name: &str) -> Option<Location> {
    let at = sources.imports.iter().find(|i| i.name == name)?.span;
    Some((sources.path(at).into(), [at.line, at.col, at.end_col]))
}

pub(crate) fn module_uses<'p>(plan: &'p Plan, map: &SourceMap) -> BTreeMap<&'p str, Location> {
    reached(plan)
        .filter_map(|(_, name, _, _)| Some((name, module_use(map.parts().1, name)?)))
        .collect()
}

/// Keep package-use locations beside the plan, tied to its bytes.
pub fn module_plan_map(plan: &Plan, bytes: &[u8], map: &SourceMap, full: bool) -> Option<String> {
    let uses = module_uses(plan, map);
    if uses.is_empty() {
        return full.then(|| map.json(bytes));
    }
    let mut doc = if full {
        serde_json::from_str(&map.json(bytes)).expect("compiler map is JSON")
    } else {
        json!({"digest": plan_digest(bytes)})
    };
    doc["moduleUses"] = json!(uses);
    Some(doc.to_string())
}

fn encoded_use(plan: &Plan, input: &Path) -> Option<BTreeMap<String, Location>> {
    let doc = crate::package_views::read(&input.with_extension("plan.map.json"))?;
    if doc["digest"] != plan_digest(&plan.encode()) {
        return None;
    }
    serde_json::from_value(doc["moduleUses"].clone()).ok()
}

fn declaration_text<'a>(sources: &'a Sources, digest: &str) -> Option<&'a str> {
    let index = sources.digests.iter().position(|hash| hash == digest)?;
    Some(&sources.texts[index])
}

fn declaration(pkg: &str, digest: &str, sources: Option<&Sources>, input: &Path) -> Option<Value> {
    if let Some(sources) = sources {
        return serde_json::from_str(declaration_text(sources, digest)?).ok();
    }
    // Saved source locations are for display. Resolve through the encoded
    // plan's directory and require the bytes the compiler selected.
    let dir = crate::app_root(input).ok()?;
    let resolved = resolve::resolve(pkg, &dir, &Origin::App, &dir, &mut Vec::new()).ok()?;
    let text = resolved.read(&dir).ok()?;
    (plan_digest(text.as_bytes()) == digest).then(|| serde_json::from_str(&text).ok())?
}

/// Check the reached package declarations for the build's target.
pub fn check_plan_target(
    plan: &Plan,
    target: &str,
    map: Option<&SourceMap>,
    input: &Path,
) -> Result<(), Vec<CompileError>> {
    check_target(plan, target, map.map(|m| m.parts().1), input)
}

pub(crate) fn check_target(
    plan: &Plan,
    target: &str,
    sources: Option<&Sources>,
    input: &Path,
) -> Result<(), Vec<CompileError>> {
    check_target_with(plan, target, sources, input, |pkg, digest| {
        declaration(pkg, digest, sources, input)
    })
}

fn check_target_with(
    plan: &Plan,
    target: &str,
    sources: Option<&Sources>,
    input: &Path,
    declaration: impl Fn(&str, &str) -> Option<Value>,
) -> Result<(), Vec<CompileError>> {
    let mut seen = BTreeSet::new();
    let mut reported = BTreeSet::new();
    let mut errors = Vec::new();
    let saved = std::cell::LazyCell::new(|| encoded_use(plan, input).unwrap_or_default());
    // Each reached slice is checked: a package can be admitted on a target while one of
    // its slices is refused there. A package-wide finding is reported once.
    for (pkg, name, slice, digest) in
        reached(plan).filter(|(pkg, _, slice, digest)| seen.insert((*pkg, *slice, *digest)))
    {
        let (id, message) = match declaration(pkg, digest)
            .filter(|d| d["kind"] == "module-schema" && d["name"] == pkg)
        {
            Some(decl) => {
                if let Some(why) = decl["targetRefusals"][target].as_str() {
                    if !reported.insert((pkg, digest)) {
                        continue;
                    }
                    ("contract-module-target-unsupported", format!("`{pkg}` is not supported on `{target}`: {why}"))
                } else if let Some(why) = decl["slices"][slice]["targetRefusals"][target].as_str() {
                    ("contract-module-target-unsupported", format!("`{pkg}` slice `{slice}` is not supported on `{target}`: {why}"))
                } else {
                    continue;
                }
            }
            None if !reported.insert((pkg, digest)) => continue,
            None => ("contract-use-standard-unavailable", format!("cannot verify `{pkg}`'s compiled declaration; restore it or rebuild from source")),
        };
        let location = match sources {
            Some(sources) => module_use(sources, name),
            None => saved.get(name).cloned(),
        };
        let (file, [line, col, end]) = location.unwrap_or_else(|| (input.into(), [0; 3]));
        let mut error = name_error(id, message, Span::at(line, col, end, 0));
        error.file = Some(file.into());
        errors.push(error);
    }
    errors.is_empty().then_some(()).ok_or(errors)
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct PackageStep {
    specifier: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    view: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    from_app: bool,
    /// A data import's directory below the source root, where it resolves.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    within: String,
}

impl PackageStep {
    pub(crate) fn source(specifier: &str) -> Self {
        Self {
            specifier: specifier.into(),
            view: false,
            from_app: false,
            within: String::new(),
        }
    }

    pub(crate) fn view(specifier: &str) -> Self {
        Self {
            view: true,
            ..Self::source(specifier)
        }
    }

    pub(crate) fn data(specifier: &str, within: String) -> Self {
        Self {
            from_app: true,
            within,
            ..Self::source(specifier)
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct SavedPackage {
    pub(crate) name: String,
    pub(crate) digest: String,
    pub(crate) operations: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) events: BTreeSet<(String, String)>,
    pub(crate) path: Vec<PackageStep>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) implementations: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) web_provider: Option<ProviderIdentity>,
    #[serde(skip)]
    pub(crate) selected_provider: Option<Result<WebProvider, String>>,
    #[serde(skip)]
    pub(crate) owner: Option<String>,
}

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ProviderIdentity {
    name: String,
    digest: String,
}

#[derive(Clone, serde::Serialize)]
pub(crate) struct WebProvider {
    #[serde(flatten)]
    identity: ProviderIdentity,
    file: PathBuf,
    declaration: Value,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedAdmission<T> {
    digest: String,
    role: String,
    importer: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    source_root: String,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    linked_locals: BTreeSet<String>,
    packages: T,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    declarations: Option<String>,
}

/// The build-only package record for a saved plan.
pub fn package_admission_path(plan: &Path) -> PathBuf {
    let mut path = plan.as_os_str().to_os_string();
    path.push(".admission.json");
    path.into()
}

/// Encode the package roster independently of the runtime plan.
pub fn saved_package_admission(
    bytes: &[u8],
    map: &SourceMap,
    declarations: Option<String>,
) -> String {
    encode_admission(bytes, map.parts().1, "app", None, declarations)
}

pub(crate) fn saved_entry_admission(plan: &Plan, sources: &Sources, role: &str) -> String {
    encode_admission(&plan.encode(), sources, role, Some(plan), None)
}

/// A saved action keeps a built-in command's opcode even when it has no module row.
fn uses_clipboard_writer(plan: &Plan) -> bool {
    plan.module_named("copyText").is_none()
        && plan.actions.iter().any(|action| {
            let code = plan.read_code(plan.code(action.body)).0;
            exact_plan::bytecode::instructions(code)
                .flatten()
                .any(|op| {
                    op.op == Opcode::Command
                        && plan.strings.get(op.args[0] as usize).is_some()
                        && plan.str(StrId(op.args[0] as u32)) == "copyText"
                })
        })
}

fn encode_admission(
    bytes: &[u8],
    sources: &Sources,
    role: &str,
    entry: Option<&Plan>,
    declarations: Option<String>,
) -> String {
    let mut packages = sources.package_admission.clone();
    if let Some(plan) = entry {
        let events: BTreeSet<_> = compiled_events(plan)
            .map(|event| (event.package, event.name))
            .collect();
        for row in &mut packages {
            row.events
                .retain(|(interface, name)| events.contains(&(interface.as_str(), name.as_str())));
            let operations: BTreeSet<_> = compiled_calls(plan)
                .filter(|call| {
                    call.schema.is_none_or(|digest| digest == row.digest)
                        && call
                            .owner
                            .as_deref()
                            .map_or(call.package == row.name, |owner| {
                                row.owner.as_deref() == Some(owner)
                            })
                })
                .map(|call| call.operation)
                .chain(row.events.iter().map(|(_, name)| name.as_str()))
                .collect();
            row.operations.retain(|name| {
                operations.contains(name.as_str())
                    || (row.name.starts_with("local/")
                        && plan.views.iter().any(|view| {
                            plan.str(view.package) == row.name
                                && plan.str(view.tag)
                                    == exact_module_schema::local::view_tag(&row.name, name)
                        }))
                    || (row.name == "@exact/clipboard"
                        && name == "writeText"
                        && uses_clipboard_writer(plan))
            });
        }
    }
    serde_json::to_string(&SavedAdmission {
        digest: plan_digest(bytes),
        role: role.into(),
        importer: portable_path(&sources.admission_importer),
        source_root: portable_path(&sources.admission_root),
        linked_locals: sources.linked_locals.clone(),
        packages,
        declarations,
    })
    .expect("package admission is serializable")
}

pub(crate) fn operation_owner(substitute: &str) -> Option<String> {
    owner_of(&serde_json::from_str::<Value>(substitute).ok()?)
}

fn owner_of(substitute: &Value) -> Option<String> {
    substitute["owner"].as_str().map(str::to_owned)
}

struct CompiledCall<'a> {
    package: &'a str,
    operation: &'a str,
    /// The plan row's kind: a `send`, or else a `source`.
    send: bool,
    owner: Option<String>,
    schema: Option<&'a str>,
}

fn compiled_calls(plan: &Plan) -> impl Iterator<Item = CompiledCall<'_>> {
    // Legacy packages also emit sibling signatures for their substitutes.
    // Resources, route lists and sends name their sources. Lowering marks
    // checked unit effects because their opcode is shared with host commands.
    let legacy_sources = std::cell::LazyCell::new(|| {
        plan.resources
            .iter()
            .map(|resource| resource.source)
            .chain(plan.routes.iter().map(|route| route.pages))
            .chain(
                plan.actions
                    .iter()
                    .flat_map(|action| exact_plan::bytecode::instructions(plan.code(action.body)))
                    .flatten()
                    .filter_map(|instruction| match instruction.op {
                        Opcode::Send => Some(StrId(instruction.args[1] as u32)),
                        _ => None,
                    }),
            )
            .collect::<BTreeSet<_>>()
    });
    plan.modules.iter().filter_map(move |module| {
        let schema = plan
            .str(module.request)
            .strip_prefix("schema:")
            .and_then(|request| request.split_once(':').map(|(_, digest)| digest));
        let source = plan.sources[module.source.0 as usize].name;
        let substitute: Value =
            serde_json::from_str(plan.str(module.substitute)).unwrap_or_default();
        (schema.is_some()
            || legacy_sources.contains(&source)
            || substitute["compiledEffect"] == true)
            .then(|| CompiledCall {
                package: plan.str(module.package),
                operation: plan.str(module.declared),
                send: module.send,
                owner: owner_of(&substitute),
                schema,
            })
    })
}

struct CompiledEvent<'a> {
    package: &'a str,
    name: &'a str,
    raised: &'a str,
    hold: u32,
    budget: u32,
}

fn compiled_events(plan: &Plan) -> impl Iterator<Item = CompiledEvent<'_>> {
    plan.module_events.iter().map(|event| CompiledEvent {
        package: plan.str(event.package),
        name: plan.str(event.declared),
        raised: plan.str(event.raised),
        hold: event.hold,
        budget: event.budget,
    })
}

/// Whether a declaration declares this compiled call. A schema call names
/// its schema's digest; a legacy one needs the declaration's own entry of
/// the row's kind, a `send` for a send and a `source` for a source.
fn declares_call(declaration: &Value, call: &CompiledCall<'_>) -> bool {
    let kind = if call.send { "send" } else { "source" };
    call.schema.is_some()
        || declaration["names"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|entry| entry[kind] == call.operation)
}

/// Whether a declaration's own entry compiles to this event row.
fn declares_event(declaration: &Value, event: &CompiledEvent<'_>) -> bool {
    declaration["names"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|entry| {
            entry["event"] == event.name
                && entry["raised"] == event.raised
                && entry["hold"].as_u64() == Some(event.hold.into())
                && entry["budget"].as_u64().unwrap_or(0) == u64::from(event.budget)
        })
}

pub(crate) fn portable_path(path: &Path) -> String {
    path.iter()
        .map(|part| part.to_str().expect("captured source path is UTF-8"))
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn relative_source_root(app: &Path, source: &Path) -> Option<PathBuf> {
    let (a, b) = (app.components(), source.components());
    let shared = a.clone().zip(b.clone()).take_while(|(a, b)| a == b).count();
    if shared == 0
        || !b
            .clone()
            .skip(shared)
            .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(
        a.skip(shared)
            .map(|_| std::ffi::OsStr::new(".."))
            .chain(b.skip(shared).map(|part| part.as_os_str()))
            .collect(),
    )
}

fn read_package_admission(
    plan: &Plan,
    bytes: &[u8],
    input: &Path,
    role: &str,
) -> Result<SavedAdmission<Vec<SavedPackage>>, CompileError> {
    let path = package_admission_path(input);
    let refuse = |reason: &str| {
        let mut error = name_error(
            "contract-use-declaration",
            format!("cannot verify compiled package admission: {reason}; rebuild from source"),
            Span::default(),
        );
        error.file = Some(path.clone().into());
        error
    };
    if plan
        .strings
        .iter()
        .zip(plan.strings.iter().skip(1))
        .any(|(a, b)| a == "exact.package-admission.v1" && a == b)
    {
        return Err(refuse(
            "this plan uses an obsolete package record in its runtime bytes",
        ));
    }
    let record = match std::fs::read(&path) {
        Ok(record) => record,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(refuse("the sidecar is missing"));
        }
        Err(error) => return Err(refuse(&error.to_string())),
    };
    let record: SavedAdmission<Vec<SavedPackage>> =
        serde_json::from_slice(&record).map_err(|error| refuse(&error.to_string()))?;
    if record.digest != plan_digest(bytes) {
        return Err(refuse("the sidecar belongs to different plan bytes"));
    }
    if record.role != role {
        return Err(refuse(&format!(
            "the sidecar has entry role `{}`, expected `{role}`",
            record.role
        )));
    }
    if !portable_relative(&record.importer, false)
        || !portable_relative(&record.source_root, true)
        || !record
            .packages
            .iter()
            .flat_map(|row| &row.path)
            .all(|step| portable_relative(&step.within, true))
    {
        return Err(refuse(
            "the source root or an importer directory is not portable",
        ));
    }
    Ok(record)
}

fn portable_relative(path: &str, allow_parents: bool) -> bool {
    let mut parents = allow_parents;
    path.is_empty()
        || path.split('/').all(|part| {
            if part == ".." && parents {
                return true;
            }
            parents = false;
            !matches!(part, "" | "." | "..") && !part.contains(['\\', ':', '\0'])
        })
}

/// Check a saved web plan and every plan it carries against one manifest.
pub fn admit_saved_web_plan(
    plan: &Plan,
    bytes: &[u8],
    input: &Path,
    app: &Path,
    captured: Option<crate::CapturedManifest<'_>>,
    carried: &[(String, PathBuf)],
) -> Result<(crate::Manifest, Value, String, Option<String>), Vec<CompileError>> {
    let root = app.canonicalize().map_err(|error| {
        vec![name_error(
            "contract-use-unreadable",
            format!("{}: {error}", app.display()),
            Span::default(),
        )]
    })?;
    let document = crate::Manifest::inspect_captured(&root, captured);
    let primary = saved_requirements(&root, &document, plan, bytes, input, "app")?;
    let mut entries = Vec::new();
    for (kind, path) in carried {
        let refuse = |reason: String| {
            let mut error = name_error("contract-use-declaration", reason, Span::default());
            error.file = Some(path.clone().into());
            vec![error]
        };
        let Some(role) = carried_role(&document.0, kind) else {
            return Err(refuse(format!(
                "saved entry `{kind}` is no longer declared; rebuild the bake"
            )));
        };
        let bytes = std::fs::read(path).map_err(|error| refuse(error.to_string()))?;
        let plan = if kind == crate::manifest::WATCH_KIND {
            Plan::decode(&bytes)
        } else {
            Plan::decode_snapshot(&bytes, kind)
        }
        .map_err(|error| refuse(error.to_string()))?;
        if let Some(refusal) = crate::Manifest::web_account_of(&plan, None, path) {
            return Err(vec![refusal]);
        }
        let mut sanitized = plan.clone();
        sanitized.clear_account_initials(&sanitized.resource_sources());
        if sanitized.encode() != plan.encode() {
            let mut error = name_error(
                "web-plan-account-answers",
                format!(
                    "saved entry `{kind}` carries baked answers from an account-scoped source; rebuild the bake without account answers"
                ),
                Span::default(),
            );
            error.file = Some(path.clone().into());
            return Err(vec![error]);
        }
        entries.push(saved_requirements(
            &root, &document, &plan, &bytes, path, role,
        )?);
    }
    let uses: Vec<_> = std::iter::once(&primary)
        .chain(&entries)
        .flat_map(|entry| entry.packages.iter())
        .flat_map(|package| {
            // The selected web provider's requirements apply to the operations
            // the plan reaches through its interface.
            std::iter::once(&package.requirements)
                .chain(&package.provider_requirements)
                .map(|requirements| crate::preflight::PackageUse {
                    name: &package.name,
                    metadata: Some(requirements),
                    operations: package.operations.iter().map(String::as_str).collect(),
                })
        })
        .collect();
    let carried_watch = carried
        .iter()
        .any(|(kind, _)| kind == crate::manifest::WATCH_KIND);
    let manifest = crate::sources::preflight_saved(&root, document, "web", &uses, carried_watch)
        .map_err(|errors| {
            errors
                .into_iter()
                .map(crate::PreflightDiagnostic::compile_error)
                .collect::<Vec<_>>()
        })?;
    if let Some(refusal) = crate::Manifest::web_account_of(plan, Some(&manifest.json), input) {
        return Err(vec![refusal]);
    }
    let bindings = bindings(plan, &manifest, |package| {
        primary.packages.iter().rev().find_map(|selected| {
            (selected.name == package && selected.declaration.json["kind"] == "interface")
                .then_some((&selected.declaration, selected.provider.as_ref()))
        })
    });
    let sidecar =
        serde_json::to_string(&primary.record).expect("package admission is serializable");
    Ok((manifest, bindings, sidecar, primary.record.declarations))
}

fn carried_role(manifest: &crate::Manifest, kind: &str) -> Option<&'static str> {
    if kind == crate::manifest::WATCH_KIND {
        return manifest.watch().ok().flatten().map(|_| "watch");
    }
    if manifest
        .widgets()
        .unwrap_or_default()
        .iter()
        .any(|entry| entry.kind == kind)
    {
        return Some("widget");
    }
    manifest
        .live_activities()
        .unwrap_or_default()
        .iter()
        .any(|entry| entry.kind == kind)
        .then_some("activity")
}

struct AdmittedEntry {
    record: SavedAdmission<Vec<SavedPackage>>,
    packages: Vec<AdmittedPackage>,
}

struct AdmittedPackage {
    name: String,
    declaration: SelectedDeclaration,
    requirements: crate::preflight::PackageRequirements,
    operations: BTreeSet<String>,
    provider: Option<Result<WebProvider, String>>,
    provider_requirements: Option<crate::preflight::PackageRequirements>,
}

fn saved_requirements(
    root: &Path,
    document: &crate::manifest::Inspected,
    plan: &Plan,
    bytes: &[u8],
    input: &Path,
    role: &str,
) -> Result<AdmittedEntry, Vec<CompileError>> {
    let record = read_package_admission(plan, bytes, input, role).map_err(|error| vec![error])?;
    if plan.app_id != document.0.id {
        let mut error = name_error(
            "manifest-app-id-mismatch",
            format!("saved plan names app `{}` but the selected manifest names `{}`; select its app or rebuild from source", plan.app_id, document.0.id),
            Span::default(),
        );
        error.file = Some(document.1.clone().into());
        return Err(vec![error]);
    }
    if role == "app"
        && document
            .0
            .linked_locals()
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
            != record.linked_locals
    {
        let mut error = name_error(
            "manifest-link-changed",
            "The saved plan links a different set of app-owned packages. Rebuild from source."
                .into(),
            Span::default(),
        );
        error.file = Some(document.1.clone().into());
        return Err(vec![error]);
    }
    let source_root = resolve::lexical(&root.join(&record.source_root));
    let importer = source_root.join(&record.importer);
    let selected: Vec<_> = record
        .packages
        .iter()
        .map(|row| {
            (
                row,
                resolved_declaration(&source_root, &importer, &row.path).filter(|declaration| {
                    declaration.digest == row.digest && declaration.name == row.name
                }),
            )
        })
        .collect();
    if role == "app" {
        check_target_with(plan, "web", None, input, |pkg, digest| {
            selected.iter().find_map(|(row, declaration)| {
                let declaration = declaration.as_ref()?;
                (row.name == pkg && declaration.digest == digest).then(|| declaration.json.clone())
            })
        })?;
    }

    let mut packages = Vec::new();
    let mut errors = Vec::new();
    let mut declarations = crate::declaration::DeclarationFiles::default();
    let calls: Vec<_> = compiled_calls(plan).collect();
    let extensions: BTreeSet<_> = plan.package_extensions().into_values().collect();
    let mut verified = vec![false; calls.len()];
    let compiled: Vec<_> = compiled_events(plan).collect();
    let mut events: BTreeSet<_> = compiled.iter().map(|e| (e.package, e.name)).collect();
    for (row, declaration) in selected {
        let refuse = |message: String, path: &Path| {
            let mut error = name_error("contract-use-declaration", message, Span::default());
            error.file = Some(path.into());
            error
        };
        let Some(mut declaration) = declaration else {
            errors.push(refuse(
                format!(
                    "cannot verify `{}`'s compiled declaration; restore it or rebuild from source",
                    row.name
                ),
                input,
            ));
            continue;
        };
        match admission_requirements(&mut declaration, row, &mut declarations) {
            Ok(requirements) => {
                let mut operations = row.operations.clone();
                if row.name == "@exact/clipboard" && uses_clipboard_writer(plan) {
                    operations.insert("writeText".into());
                }
                let kind = declaration.json["kind"].as_str();
                let interface = match kind {
                    Some("implementation") => {
                        declaration.json["implements"]
                            .as_str()
                            .and_then(|implements| {
                                implements.rsplit_once('@').map(|(interface, _)| interface)
                            })
                    }
                    _ => Some(row.name.as_str()),
                };
                let mut provider = None;
                let mut provider_requirements = None;
                // Every entry role, and an interface the plan reaches without
                // an extension, binds the provider its build recorded.
                if kind == Some("interface") {
                    match select_web_provider(root, &document.0, &declaration, None).transpose() {
                        Ok(current)
                            if current.as_ref().map(|provider| &provider.identity)
                                == row.web_provider.as_ref() =>
                        {
                            if let Some(current) = &current {
                                match crate::preflight::PackageRequirements::provider(
                                    &current.declaration,
                                ) {
                                    Ok(requirements) => provider_requirements = Some(requirements),
                                    Err(message) => errors.push(refuse(message, &current.file)),
                                }
                            }
                            provider = current.map(Ok);
                        }
                        result => {
                            let expected = row
                                .web_provider
                                .as_ref()
                                .map_or("none", |provider| provider.name.as_str());
                            let detail = result
                                .err()
                                .map_or(String::new(), |error| format!(" ({error})"));
                            errors.push(refuse(
                                format!("cannot verify `{}`'s compiled web provider `{expected}`{detail}; restore it or rebuild from source", row.name),
                                &declaration.file,
                            ));
                        }
                    }
                }
                // The plan names an event's interface, not its declaration. Each
                // admitted declaration whose entry compiles to the same row could
                // have provided it, so each one's requirements apply.
                for event in &compiled {
                    if Some(event.package) == interface && declares_event(&declaration.json, event)
                    {
                        operations.insert(event.name.to_owned());
                    }
                }
                for (event_interface, name) in &row.events {
                    if Some(event_interface.as_str()) == interface
                        && compiled.iter().any(|event| {
                            event.package == event_interface
                                && event.name == name
                                && declares_event(&declaration.json, event)
                        })
                    {
                        events.remove(&(event_interface.as_str(), name.as_str()));
                    } else {
                        errors.push(refuse(
                            format!("cannot verify `{}`'s compiled event `{name}`; restore its declaration or rebuild from source", row.name),
                            &declaration.file,
                        ));
                    }
                }
                for (call, verified) in calls.iter().zip(&mut verified) {
                    if Some(call.package) == interface
                        && call.owner == declaration.owner
                        && call.schema
                            == (kind == Some("module-schema")).then_some(row.digest.as_str())
                        && declares_call(&declaration.json, call)
                    {
                        *verified = true;
                        operations.insert(call.operation.to_owned());
                    }
                }
                packages.push(AdmittedPackage {
                    name: row.name.clone(),
                    declaration,
                    requirements,
                    operations,
                    provider,
                    provider_requirements,
                });
            }
            Err(message) => errors.push(refuse(message, &declaration.file)),
        }
    }
    for (package, event) in events {
        let mut error = name_error(
            "contract-use-declaration",
            format!("cannot verify the compiled provider of `{package}` event `{event}`; rebuild from source"),
            Span::default(),
        );
        error.file = Some(input.into());
        errors.push(error);
    }
    for package in extensions {
        if record.packages.iter().all(|row| row.name != package) {
            let mut error = name_error(
                "contract-use-declaration",
                format!("cannot verify `{package}`'s compiled declaration; rebuild from source"),
                Span::default(),
            );
            error.file = Some(input.into());
            errors.push(error);
        }
    }
    for (call, verified) in calls.iter().zip(verified) {
        if !verified {
            let owner = call.owner.as_deref().unwrap_or(call.package);
            let mut error = name_error(
                "contract-use-declaration",
                format!(
                    "cannot verify `{owner}`'s compiled declaration for `{}`; rebuild from source",
                    call.operation
                ),
                Span::default(),
            );
            error.file = Some(input.into());
            errors.push(error);
        }
    }
    if errors.is_empty() {
        Ok(AdmittedEntry { record, packages })
    } else {
        Err(errors)
    }
}

fn admission_requirements(
    declaration: &mut SelectedDeclaration,
    row: &SavedPackage,
    files: &mut crate::declaration::DeclarationFiles,
) -> Result<crate::preflight::PackageRequirements, String> {
    use crate::preflight::{ModuleRequirements, PackageRequirements};
    match declaration.json["kind"].as_str() {
        Some("module-schema") => {
            ModuleRequirements::read(&declaration.json).map(PackageRequirements::Module)
        }
        Some("implementation") => PackageRequirements::interface(&declaration.json),
        Some("interface") => {
            let implementations = crate::declaration::endorsed(&declaration.root, files)?;
            let digests: BTreeMap<_, _> = implementations
                .iter()
                .map(|row| (row.subpath.clone(), row.digest.clone()))
                .collect();
            if digests != row.implementations {
                return Err(format!("cannot verify `{}`'s compiled implementation declaration digest; restore it or rebuild from source", row.name));
            }
            declaration.endorsed = implementations;
            PackageRequirements::interface(&declaration.json)
        }
        _ => Err(format!(
            "cannot verify `{}`'s compiled declaration; rebuild from source",
            row.name
        )),
    }
}

struct SelectedDeclaration {
    name: String,
    file: PathBuf,
    root: PathBuf,
    version: String,
    json: Value,
    digest: String,
    owner: Option<String>,
    endorsed: Vec<crate::declaration::Endorsed>,
}

fn resolved_declaration(
    app: &Path,
    importer: &Path,
    path: &[PackageStep],
) -> Option<SelectedDeclaration> {
    let mut dir = importer.to_path_buf();
    let mut origin = Origin::App;
    let mut resolved = None;
    for step in path {
        let next = if step.view {
            resolve::resolve_view(&step.specifier, app, &mut Vec::new(), true)
        } else {
            let from = if step.from_app {
                resolve::lexical(&app.join(&step.within))
            } else {
                dir.clone()
            };
            resolve::resolve_within(&step.specifier, &from, &origin, app, &mut Vec::new(), true)
        }
        .ok()?;
        dir = next.key.parent()?.to_path_buf();
        origin = next.origin.clone();
        resolved = Some(next);
    }
    let resolved = resolved?;
    let text = resolved.read(app).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    let (name, root, version, owner) = match resolved.origin {
        Origin::Package {
            name,
            root,
            version,
            manifest,
        } => {
            let owner = if json["kind"] == "implementation" {
                let package =
                    serde_json::from_str(&resolve::read_under(&root, &manifest).ok()?).ok()?;
                Some(
                    crate::declaration::exported_owner(&name, &root, &resolved.key, &package)
                        .ok()?,
                )
            } else {
                None
            };
            (name, root, version, owner)
        }
        Origin::Pinned(name) => (
            name,
            resolved.key.parent()?.to_path_buf(),
            String::new(),
            None,
        ),
        _ => return None,
    };
    Some(SelectedDeclaration {
        name,
        file: resolved.key,
        root,
        version,
        json,
        digest: plan_digest(text.as_bytes()),
        owner,
        endorsed: Vec::new(),
    })
}

/// The web packager's interface declarations and settings, from the compiler's
/// selected files and the manifest that admission accepted.
pub fn web_package_bindings(plan: &Plan, map: &SourceMap, manifest: &crate::Manifest) -> Value {
    let sources = map.parts().1;
    let selected = source_interfaces(sources);
    bindings(plan, manifest, |package| {
        let declaration = selected.get(package)?;
        let row = sources
            .package_admission
            .iter()
            .find(|row| row.digest == declaration.digest && row.name == package);
        Some((
            declaration,
            row.and_then(|row| row.selected_provider.as_ref()),
        ))
    })
}

fn source_interfaces(sources: &Sources) -> BTreeMap<&str, SelectedDeclaration> {
    (0..sources.origins.len())
        .filter_map(|index| source_interface(sources, index))
        .collect()
}

fn source_interface(sources: &Sources, index: usize) -> Option<(&str, SelectedDeclaration)> {
    let Origin::Package {
        name,
        root,
        version,
        ..
    } = &sources.origins[index]
    else {
        return None;
    };
    let file = &sources.paths()[index];
    if file.file_name()? != "exact.json" {
        return None;
    }
    let json: Value = serde_json::from_str(&sources.texts[index]).ok()?;
    (json["kind"] == "interface").then(|| {
        (
            name.as_str(),
            SelectedDeclaration {
                name: name.clone(),
                file: file.clone(),
                root: root.clone(),
                version: version.clone(),
                json,
                digest: sources.digests[index].clone(),
                owner: None,
                endorsed: sources.endorsed.get(&index).cloned().unwrap_or_default(),
            },
        )
    })
}

/// The web provider of each loaded interface, selected once during admission:
/// its requirements are checked and the same record is published and bundled.
pub(crate) fn source_web_providers(
    app: &Path,
    manifest: &crate::Manifest,
    sources: &Sources,
    indices: impl IntoIterator<Item = usize>,
    mut observed: Option<&mut Vec<PathBuf>>,
) -> BTreeMap<usize, Result<WebProvider, String>> {
    indices
        .into_iter()
        .filter_map(|index| {
            let (_, interface) = source_interface(sources, index)?;
            Some((
                index,
                select_web_provider(app, manifest, &interface, observed.as_deref_mut())?,
            ))
        })
        .collect()
}

impl WebProvider {
    pub(crate) fn identity(&self) -> ProviderIdentity {
        self.identity.clone()
    }

    pub(crate) fn requirements(&self) -> Result<crate::preflight::PackageRequirements, String> {
        crate::preflight::PackageRequirements::provider(&self.declaration)
    }
}

fn select_web_provider(
    app: &Path,
    manifest: &crate::Manifest,
    interface: &SelectedDeclaration,
    mut observed: Option<&mut Vec<PathBuf>>,
) -> Option<Result<WebProvider, String>> {
    let name = &interface.name;
    let covers = |json: &Value| {
        json["kind"] == "implementation"
            && json["implements"]
                .as_str()
                .is_some_and(|specifier| implemented(specifier).0 == name)
            && json["targets"]
                .as_array()
                .is_some_and(|targets| targets.iter().any(|target| target == "web"))
    };
    // A workspace member selects only what its own manifest declares.
    let installed = |specifier: &str| {
        let mut discarded = Vec::new();
        let consulted = observed.as_deref_mut().unwrap_or(&mut discarded);
        let resolved = resolve::resolve_view(specifier, app, consulted, true).ok()?;
        if resolved.key.file_name()? != "exact.json" {
            return None;
        }
        let text = resolved.read(app).ok()?;
        let declaration = serde_json::from_str(&text).ok()?;
        covers(&declaration).then(|| WebProvider {
            identity: ProviderIdentity {
                name: specifier.into(),
                digest: plan_digest(text.as_bytes()),
            },
            file: resolved.key,
            declaration,
        })
    };
    let selected = select_installed_provider(app, manifest, interface, &covers, installed)?;
    Some(selected.and_then(|provider| with_entry(provider, observed)).and_then(|provider| {
        let implements = provider.declaration["implements"].as_str().unwrap_or_default();
        let range = implemented(implements).1.trim();
        if range.is_empty() {
            return Err(format!(
                "bake-implementation-mismatch: {} implements `{implements}`, which names no version range of {name}; write `{name}@<range>`",
                provider.identity.name
            ));
        }
        if interface.version.is_empty() {
            return Ok(provider);
        }
        match satisfies(&interface.version, range) {
            Ok(true) => Ok(provider),
            Ok(false) => Err(format!(
                "bake-implementation-mismatch: {} implements {implements}, and the installed {name} is {}",
                provider.identity.name, interface.version
            )),
            Err(error) => Err(format!(
                "bake-implementation-mismatch: {} implements {implements}, which is not a version range of {name} ({error})",
                provider.identity.name
            )),
        }
    }))
}

/// A selected provider's declared JavaScript entry, beside its declaration,
/// is a file: every selection is refused without it, whether or not the plan
/// reaches an extension the bundle would load it for.
fn with_entry(
    provider: WebProvider,
    observed: Option<&mut Vec<PathBuf>>,
) -> Result<WebProvider, String> {
    let Some(file) = provider.declaration["sources"]["javascript"][0].as_str() else {
        return Ok(provider);
    };
    let entry = provider.file.parent().unwrap_or(Path::new("")).join(file);
    if let Some(paths) = observed {
        paths.push(entry.clone());
    }
    if entry.is_file() {
        return Ok(provider);
    }
    let name = &provider.identity.name;
    Err(format!(
        "bake-implementation-missing: {name} declares {file} as its web JavaScript, and {} is not a file; restore it or reinstall {name}",
        entry.display()
    ))
}

fn select_installed_provider(
    app: &Path,
    manifest: &crate::Manifest,
    interface: &SelectedDeclaration,
    covers: impl Fn(&Value) -> bool,
    mut installed: impl FnMut(&str) -> Option<WebProvider>,
) -> Option<Result<WebProvider, String>> {
    let name = &interface.name;
    let dependencies = crate::package_views::read(&app.join("package.json")).unwrap_or_default();
    if let Some(named) = manifest.json["implementations"][name]["web"].as_str() {
        // A workspace member selects only what its own manifest declares,
        // before any installation, local or hoisted, is read.
        let scoped = usize::from(named.starts_with('@'));
        let package = named
            .match_indices('/')
            .nth(scoped)
            .map_or(named, |(at, _)| &named[..at]);
        if !resolve::member_declares(app, package) {
            return Some(Err(format!(
                "bake-implementation-missing: app.json names {named} for {name} on web, and {} does not declare `{package}`; add it to dependencies",
                app.join("package.json").display()
            )));
        }
        return Some(installed(named).ok_or_else(|| format!(
            "bake-implementation-missing: app.json names {named} for {name} on web; install a provider that implements it for web"
        )));
    }
    let mut direct = dependencies["dependencies"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(dependency, _)| *dependency != name)
        .filter_map(|(dependency, _)| installed(dependency));
    if let Some(selected) = direct.next() {
        if let Some(other) = direct.next() {
            return Some(Err(format!(
                "bake-implementation-ambiguous: {} and {} each implement {name} for web; name one in app.json implementations",
                selected.identity.name, other.identity.name,
            )));
        }
        return Some(Ok(selected));
    }
    let mut endorsed = interface.endorsed.iter().filter(|row| covers(&row.json));
    let Some(selected) = endorsed.next() else {
        // An interface that carries no implementation of itself is answered by
        // its substitutes; one that carries some, none for web, has no web provider.
        let targets: BTreeSet<&str> = interface
            .endorsed
            .iter()
            .filter(|row| {
                row.json["implements"]
                    .as_str()
                    .is_some_and(|specifier| implemented(specifier).0 == name.as_str())
            })
            .flat_map(|row| row.json["targets"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .collect();
        return (!targets.is_empty()).then(|| Err(format!(
            "bake-implementation-missing: {name} carries implementations for {}, none for web; install a provider that implements {name} for web and name it in app.json implementations",
            targets.into_iter().collect::<Vec<_>>().join(", ")
        )));
    };
    if let Some(other) = endorsed.next() {
        return Some(Err(format!(
            "bake-implementation-ambiguous: {name}/{} and {name}/{} each implement {name} for web; name one in app.json implementations",
            selected.subpath, other.subpath,
        )));
    }
    Some(Ok(WebProvider {
        identity: ProviderIdentity {
            name: format!("{name}/{}", selected.subpath),
            digest: selected.digest.clone(),
        },
        file: selected.file.clone(),
        declaration: selected.json.clone(),
    }))
}

/// An `implements` value's interface and range: `@scope/name@range`.
fn implemented(specifier: &str) -> (&str, &str) {
    let scoped = usize::from(specifier.starts_with('@'));
    match specifier[scoped..].find('@') {
        Some(at) => (&specifier[..scoped + at], &specifier[scoped + at + 1..]),
        None => (specifier, ""),
    }
}

/// Whether `version` is in an npm range: `||` alternatives of space-separated
/// comparators (an operator may stand apart from its version), a hyphen
/// range, or a partial version as an x-range.
fn satisfies(version: &str, range: &str) -> Result<bool, semver::Error> {
    let version = semver::Version::parse(version.trim().trim_start_matches(['v', '=']))?;
    for alternative in range.split("||") {
        let mut words: Vec<String> = Vec::new();
        for word in alternative.split_whitespace() {
            match words.last_mut() {
                Some(last) if last.chars().all(|c| "<>=~^".contains(c)) => last.push_str(word),
                _ => words.push(word.to_owned()),
            }
        }
        let comparators = match words.as_slice() {
            [] => vec!["*".to_owned()],
            // A partial upper bound is inclusive of its whole range, as `<=` reads it.
            [low, dash, high] if dash == "-" => vec![
                format!(">={}", low.trim_start_matches(['v', '='])),
                format!("<={}", high.trim_start_matches(['v', '='])),
            ],
            words => words.iter().map(|word| partial(word)).collect(),
        };
        if semver::VersionReq::parse(&comparators.join(", "))?.matches(&version) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// An npm bare version is exact, and a partial one an x-range. A `v` after
/// an operator is dropped.
fn partial(word: &str) -> String {
    let operator = &word[..word.len() - word.trim_start_matches(['<', '>', '=', '~', '^']).len()];
    let bare = word[operator.len()..].trim_start_matches('v');
    let core = bare.split(['-', '+']).next().unwrap_or(bare);
    if (!operator.is_empty() && operator != "=") || core.contains(['x', 'X', '*']) {
        return format!("{operator}{bare}");
    }
    if !bare.starts_with(|c: char| c.is_ascii_digit()) {
        return word.to_owned();
    }
    match core.split('.').count() {
        1 | 2 => format!("{core}.*"),
        _ => format!("={bare}"),
    }
}

fn bindings<'a>(
    plan: &Plan,
    manifest: &crate::Manifest,
    selected: impl Fn(
        &str,
    ) -> Option<(
        &'a SelectedDeclaration,
        Option<&'a Result<WebProvider, String>>,
    )>,
) -> Value {
    let interfaces = plan
        .package_extensions()
        .into_iter()
        .filter_map(|(extension, package)| {
            let (d, provider) = selected(package)?;
            let (provider, error) = match provider {
                Some(Ok(provider)) => (Some(provider), None),
                Some(Err(error)) => (None, Some(error)),
                None => (None, None),
            };
            Some((
                extension.into(),
                json!({
                    "name": package,
                    "version": d.version,
                    "declaration": d.json,
                    "settings": manifest.json["packages"][package]["web"],
                    "provider": provider,
                    "providerError": error,
                }),
            ))
        })
        .collect();
    Value::Object(interfaces)
}

#[cfg(test)]
mod tests {
    use super::{implemented, satisfies};

    #[test]
    fn npm_ranges_read_as_npm_reads_them() {
        let cases = [
            ("1.0.0 - 2.0.0", "2.0.0", true),
            ("1.0.0 - 2.0.0", "2.0.1", false),
            ("1.0 - 2.0", "2.0.9", true),
            ("1.0 - 2.0", "2.1.0", false),
            ("1 - 2", "2.9.9", true),
            ("1 - 2", "3.0.0", false),
            ("1 - 2", "0.9.9", false),
            ("v1.0.0 - v2.0.0", "1.5.0", true),
            (">= 1.0.0 < 2.0.0", "1.9.0", true),
            (">= 1.0.0 < 2.0.0", "2.0.0", false),
            ("^v1.0.0", "1.4.0", true),
            ("^v1.0.0", "2.0.0", false),
            (">=v1.2", "1.2.0", true),
            ("~ 1.2", "1.2.7", true),
            ("~ 1.2", "1.3.0", false),
            ("=v1.0.0", "1.0.0", true),
            ("1.x", "1.9.0", true),
            ("1", "1.2.3", true),
            ("1.0.1", "1.0.0", false),
            ("~0.9.0 || 2", "1.0.0", false),
            ("~0.9.0 || 2", "2.1.0", true),
        ];
        for (range, version, expected) in cases {
            assert_eq!(
                satisfies(version, range).ok(),
                Some(expected),
                "{range} {version}"
            );
        }
    }

    #[test]
    fn an_implements_value_splits_after_its_scope() {
        assert_eq!(implemented("@fixture/x@^1.0"), ("@fixture/x", "^1.0"));
        assert_eq!(implemented("@fixture/x"), ("@fixture/x", ""));
        assert_eq!(implemented("instrument@"), ("instrument", ""));
        assert_eq!(implemented("instrument"), ("instrument", ""));
    }
}
