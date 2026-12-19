//! Package requirements evaluated over the compiler's admitted imports.

use crate::{CompileError, Manifest, MODULE_TARGETS};
use exact_module_schema::GrantSpec;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// A refusal from the offline package preflight.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PreflightDiagnostic {
    /// Stable diagnostic code.
    pub code: String,
    /// Source file or manifest holding the refusal.
    pub file: PathBuf,
    /// JSON Pointer into the named manifest or declaration, empty for source diagnostics.
    pub pointer: String,
    /// The change that can resolve the refusal.
    pub remedy: String,
    /// The missing or refused member when the pointer does not identify it.
    pub name: Option<String>,
}

impl PreflightDiagnostic {
    /// Render this refusal with the build CLI's diagnostic fields.
    pub fn to_json(&self) -> Value {
        let mut row = json!({"code": self.code, "id": self.code, "file": self.file,
            "pointer": self.pointer, "remedy": self.remedy, "message": self.remedy, "severity": "error"});
        if let Some(name) = &self.name {
            row["name"] = json!(name);
        }
        row
    }

    pub(crate) fn compile_error(self) -> CompileError {
        CompileError {
            pass: "app",
            id: self.code,
            message: if self.pointer.is_empty() {
                self.remedy
            } else {
                format!("{}: {}", self.pointer, self.remedy)
            },
            file: Some(self.file.into_boxed_path()),
            span: Default::default(),
            related: Box::new([]),
        }
    }
}

/// Check the app's Contract package imports and manifest without compiling.
pub fn preflight(app: &Path, target: Option<&str>) -> Result<(), Vec<PreflightDiagnostic>> {
    crate::sources::preflight_entries(app, target)
}

pub(crate) fn source_diagnostic(error: CompileError, path: &Path) -> PreflightDiagnostic {
    let file = error.file.map_or_else(|| path.into(), PathBuf::from);
    PreflightDiagnostic {
        code: error.id,
        file: file.canonicalize().unwrap_or(file),
        pointer: String::new(),
        remedy: error.message,
        name: None,
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModuleRequirements {
    pub(crate) operations: Vec<ModuleOperation>,
    #[serde(default)]
    config: LegacyConfig,
    slices: BTreeMap<String, Requirements>,
    target_refusals: BTreeMap<String, String>,
    #[serde(default)]
    target_requirements: BTreeMap<String, Requirements>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct ModuleOperation {
    #[serde(flatten)]
    operation: Operation,
    slice: String,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Operation {
    pub(crate) name: String,
    #[serde(default)]
    grants: Vec<GrantSpec>,
    #[serde(skip)]
    alternatives: Vec<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Requirements {
    #[serde(default)]
    grants: Vec<GrantSpec>,
    #[serde(default)]
    required_config_keys: Vec<String>,
    #[serde(default)]
    usage_descriptions: Vec<String>,
    #[serde(default)]
    android_permissions: Vec<String>,
    #[serde(default)]
    target_refusals: BTreeMap<String, String>,
}

#[derive(Clone)]
pub(crate) enum PackageRequirements {
    Module(ModuleRequirements),
    Interface(InterfaceRequirements),
}

#[derive(Clone, Deserialize)]
pub(crate) struct InterfaceRequirements {
    #[serde(default)]
    config: LegacyConfig,
    #[serde(default)]
    operations: Vec<Operation>,
}

type LegacyConfig = BTreeMap<String, BTreeMap<String, LegacySetting>>;

#[derive(Clone, Deserialize)]
pub(crate) struct LegacySetting {
    #[serde(default)]
    required: Value,
    #[serde(default)]
    missing: Option<String>,
    #[serde(rename = "type")]
    kind: String,
}

impl LegacySetting {
    fn accepts(&self, value: &Value) -> bool {
        match self.kind.as_str() {
            "string" => value.is_string(),
            "number" => value.is_number(),
            "bool" | "boolean" => value.is_boolean(),
            "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
            "object" => value.is_object(),
            "array" => value.is_array(),
            "env" => {
                value.as_object().is_some_and(|v| v.len() == 1) && nonempty(&value["env"]).is_some()
            }
            _ => false,
        }
    }
}

impl PackageRequirements {
    pub(crate) fn interface(declaration: &Value) -> Result<Self, String> {
        let mut requirements = InterfaceRequirements::deserialize(declaration)
            .map_err(|error| format!("repair the interface requirements: {error}"))?;
        for entry in declaration["names"].as_array().into_iter().flatten() {
            let Some(name) = ["source", "send", "event"]
                .into_iter()
                .find_map(|kind| entry[kind].as_str())
            else {
                continue;
            };
            // An entry without its own `grants` has the interface's; an
            // explicit empty list opts out.
            let grants = entry.get("grants").unwrap_or(&declaration["grants"]);
            // Only an unqualified wildcard applies to every call.
            let unconditional = if grants.is_object() {
                &grants["*"]
            } else {
                grants
            };
            let alternatives: Vec<_> = unconditional
                .as_str()
                .into_iter()
                .chain(unconditional.as_object().and_then(|object| {
                    if ["matches", "when", "omitted", "refuse"]
                        .iter()
                        .any(|key| object.contains_key(*key))
                    {
                        return None;
                    }
                    object.get("line").and_then(Value::as_str)
                }))
                .chain(
                    unconditional
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str),
                )
                .map(str::to_owned)
                .collect();
            if !alternatives.is_empty() {
                requirements.operations.push(Operation {
                    name: name.into(),
                    grants: Vec::new(),
                    alternatives,
                });
            }
        }
        Ok(Self::Interface(requirements))
    }

    /// A selected provider's requirements for the operations its interface
    /// reaches. Its settings are the interface's, which the packager passes.
    pub(crate) fn provider(declaration: &Value) -> Result<Self, String> {
        let mut requirements = Self::interface(declaration)?;
        if let Self::Interface(interface) = &mut requirements {
            interface.config.clear();
        }
        Ok(requirements)
    }

    pub(crate) fn operations(&self) -> impl Iterator<Item = &Operation> {
        let (module, interface) = match self {
            Self::Module(module) => (module.operations.as_slice(), &[][..]),
            Self::Interface(interface) => (&[][..], interface.operations.as_slice()),
        };
        module.iter().map(|row| &row.operation).chain(interface)
    }

    fn config(&self) -> &LegacyConfig {
        match self {
            Self::Module(module) => &module.config,
            Self::Interface(interface) => &interface.config,
        }
    }
}

impl ModuleRequirements {
    pub(crate) fn read(value: &Value) -> Result<Self, String> {
        let refuse = |error| format!("repair the module-schema admission metadata: {error}");
        let mut metadata = Self::deserialize(value).map_err(refuse)?;
        if value["name"]
            .as_str()
            .is_some_and(|n| n.starts_with("local/"))
        {
            for field in ["streams", "publishedValues", "views"] {
                for row in value[field]
                    .as_object()
                    .into_iter()
                    .flat_map(|rows| rows.values())
                {
                    metadata
                        .operations
                        .push(ModuleOperation::deserialize(row).map_err(refuse)?);
                }
            }
        }
        Ok(metadata)
    }
}

pub(crate) fn declaration_issues(
    path: &Path,
    declaration: &Value,
    shape_error: Option<&String>,
) -> Vec<PreflightDiagnostic> {
    let mut diagnostics = Vec::new();
    let mut issues = Issues::new(path, &mut diagnostics);
    if let Some(message) = shape_error {
        issues.add("contract-use-declaration", "/shapes", message.clone());
    }
    for (index, operation) in declaration["operations"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let slice = &operation["slice"];
        if !slice
            .as_str()
            .is_some_and(|slice| declaration["slices"].get(slice).is_some())
        {
            issues.add(
                "contract-use-declaration",
                format!("/operations/{index}/slice"),
                format!(
                    "Name a declared slice for operation {} instead of {slice}.",
                    operation["name"]
                ),
            );
        }
    }
    diagnostics
}

/// A roster entry keeps its authored position even though both spellings
/// mean a package name with per-target settings.
struct PackageEntry<'a> {
    pointer: String,
    settings: Option<&'a Value>,
}

fn roster(packages: &Value) -> BTreeMap<&str, PackageEntry<'_>> {
    if let Some(names) = packages.as_array() {
        return names
            .iter()
            .enumerate()
            .filter_map(|(index, name)| {
                Some((
                    name.as_str()?,
                    PackageEntry {
                        pointer: format!("/packages/{index}"),
                        settings: None,
                    },
                ))
            })
            .collect();
    }
    packages
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, settings)| {
            (
                name.as_str(),
                PackageEntry {
                    pointer: format!("/packages/{}", segment(name)),
                    settings: Some(settings),
                },
            )
        })
        .collect()
}

pub(crate) fn lists_package(manifest: &Manifest, name: &str) -> bool {
    roster(&manifest.json["packages"]).contains_key(name)
}

/// The targets whose requirements apply: the selected one, else the declared
/// hosts. None means every platform that carries one.
pub(crate) fn selected_targets<'a>(manifest: &Value, target: Option<&'a str>) -> Vec<&'a str> {
    let hosts = manifest["host"].as_object();
    target.map_or_else(
        || {
            MODULE_TARGETS
                .iter()
                .copied()
                .filter(|target| hosts.is_some_and(|host| host.contains_key(*target)))
                .collect()
        },
        |target| vec![target],
    )
}

#[derive(Clone)]
pub(crate) struct PackageUse<'a> {
    pub(crate) name: &'a str,
    pub(crate) metadata: Option<&'a PackageRequirements>,
    pub(crate) operations: BTreeSet<&'a str>,
}

pub(crate) fn check_packages<'a>(
    issues: &mut Issues<'_>,
    manifest: &Manifest,
    target: Option<&str>,
    used: &[PackageUse<'a>],
    saved: &[PackageUse<'a>],
    complete: bool,
) {
    let json = &manifest.json;
    let packages = roster(&json["packages"]);
    let targets = selected_targets(json, target);
    let names: BTreeSet<_> = used
        .iter()
        .chain(saved)
        .map(|package| package.name)
        .collect();
    for (name, entry) in &packages {
        if name.starts_with("local/") {
            if let Err(why) = exact_module_schema::local::slug(name) {
                issues.named("contract-use-local", &entry.pointer, name, why);
            }
        } else if complete && !names.contains(name) {
            issues.named(
                "manifest-package-unused",
                &entry.pointer,
                name,
                format!("Remove `{name}` or add a Contract use of it."),
            );
        }
    }
    for name in &names {
        if !packages.contains_key(name) {
            let at = match json.get("packages") {
                Some(Value::Object(_)) => format!("/packages/{}", segment(name)),
                Some(Value::Array(_)) => "/packages/-".into(),
                _ => "/packages".into(),
            };
            issues.named(
                "manifest-package-unlisted",
                at,
                name,
                format!("Add `{name}` to packages."),
            );
        }
    }
    if let Some(config) = json["config"].as_object() {
        for name in config
            .keys()
            .filter(|name| !names.contains(name.as_str()) && !packages.contains_key(name.as_str()))
        {
            issues.unknown(
                name,
                names.iter().chain(packages.keys()).copied(),
                "/config",
            );
        }
    }
    let mut known_settings = BTreeMap::<_, BTreeMap<_, BTreeSet<_>>>::new();
    for package in used.iter().chain(saved) {
        let name = package.name;
        let entry = packages.get(name);
        let pointer = entry.map_or("/packages", |entry| entry.pointer.as_str());
        if let Some(metadata) = package.metadata {
            let known = known_settings.entry(name).or_default();
            for (target, fields) in metadata.config() {
                known
                    .entry(target.as_str())
                    .or_default()
                    .extend(fields.keys().map(String::as_str));
            }
            check_legacy_config(issues, metadata.config(), name, entry, &targets);
            for op in metadata
                .operations()
                .filter(|op| package.operations.contains(op.name.as_str()))
            {
                let refused_everywhere = match metadata {
                    PackageRequirements::Module(module) => {
                        module.operation_refused_on_all(&op.name, &targets)
                    }
                    PackageRequirements::Interface(_) => false,
                };
                if refused_everywhere {
                    continue;
                }
                for grant in &op.grants {
                    check_grant(issues, name, &op.name, json, grant);
                }
                if !op.alternatives.is_empty()
                    && !op.alternatives.iter().any(|name| has_grant(json, name))
                {
                    issues.named(
                        "manifest-grant-missing",
                        "/grants/-",
                        &op.alternatives[0],
                        format!(
                            "Add one of {} to grants.",
                            op.alternatives
                                .iter()
                                .map(|name| format!("`{name}`"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    );
                }
            }
        }
        if let Some(PackageRequirements::Module(metadata)) = package.metadata {
            metadata.check(issues, package, pointer, json, &targets);
        }
    }
    for (name, known) in known_settings {
        let Some((entry, given)) = packages
            .get(name)
            .and_then(|entry| Some((entry, entry.settings?.as_object()?)))
        else {
            continue;
        };
        for (target, settings) in given {
            let at = format!("{}/{}", entry.pointer, segment(target));
            let fields = known.get(target.as_str());
            for key in settings
                .as_object()
                .into_iter()
                .flatten()
                .map(|(key, _)| key)
            {
                if !fields.is_some_and(|fields| fields.contains(key.as_str())) {
                    issues.unknown(
                        key,
                        fields.into_iter().flat_map(|fields| fields.iter().copied()),
                        &at,
                    );
                }
            }
        }
    }
}

fn check_legacy_config(
    issues: &mut Issues<'_>,
    config: &LegacyConfig,
    name: &str,
    entry: Option<&PackageEntry<'_>>,
    targets: &[&str],
) {
    if let Some((entry, given)) =
        entry.and_then(|entry| Some((entry, entry.settings?.as_object()?)))
    {
        for (target, settings) in given {
            let at = format!("{}/{}", entry.pointer, segment(target));
            let fields = config.get(target);
            for (key, value) in settings.as_object().into_iter().flatten() {
                let Some(field) = fields.and_then(|fields| fields.get(key)) else {
                    continue;
                };
                if !field.accepts(value) {
                    issues.named(
                        "manifest-value",
                        format!("{at}/{}", segment(key)),
                        key,
                        format!("Set `{key}` to a {}.", field.kind),
                    );
                }
            }
        }
    }
    for (target, fields) in config
        .iter()
        .filter(|(target, _)| targets.is_empty() || targets.contains(&target.as_str()))
    {
        for (key, field) in fields {
            if field.required != true || (field.kind == "env" && target != "web") {
                continue;
            }
            let missing = entry
                .and_then(|entry| entry.settings)
                .and_then(|settings| settings.get(target))
                .and_then(|settings| settings.get(key))
                .is_none_or(|value| value == "");
            if missing {
                let at = entry.filter(|entry| entry.settings.is_some()).map_or_else(
                    || "/packages".into(),
                    |entry| format!("{}/{}/{}", entry.pointer, segment(target), segment(key)),
                );
                issues.named(
                    field
                        .missing
                        .as_deref()
                        .unwrap_or("manifest-config-missing"),
                    at,
                    key,
                    format!(
                        r#"Set packages["{name}"]["{target}"]["{key}"] to {}."#,
                        if field.kind == "env" {
                            r#"{"env": "<VARIABLE>"}"#.to_owned()
                        } else {
                            format!("a {}", field.kind)
                        },
                    ),
                );
            }
        }
    }
}

impl ModuleRequirements {
    pub(crate) fn web_config_keys<'a>(
        &'a self,
        slices: &'a BTreeSet<&str>,
    ) -> impl Iterator<Item = &'a String> {
        self.rows(slices.iter().copied(), &["web"])
            .flat_map(|row| &row.required_config_keys)
    }

    fn rows<'a>(
        &'a self,
        slices: impl Iterator<Item = &'a str> + 'a,
        targets: &'a [&str],
    ) -> impl Iterator<Item = &'a Requirements> {
        slices.filter_map(|slice| self.slices.get(slice)).chain(
            self.target_requirements
                .iter()
                .filter(|(target, _)| targets.is_empty() || targets.contains(&target.as_str()))
                .map(|(_, row)| row),
        )
    }

    fn operation_refused_on_all(&self, op_name: &str, targets: &[&str]) -> bool {
        if targets.is_empty() {
            return false;
        }
        let Some(op) = self.operations.iter().find(|o| o.operation.name == op_name) else {
            return false;
        };
        let Some(slice) = self.slices.get(&op.slice) else {
            return false;
        };
        targets.iter().all(|target| {
            self.target_refusals.contains_key(*target)
                || slice.target_refusals.contains_key(*target)
        })
    }

    fn check(
        &self,
        issues: &mut Issues<'_>,
        package: &PackageUse<'_>,
        pointer: &str,
        manifest: &Value,
        targets: &[&str],
    ) {
        let name = package.name;
        // A shared type's owner contributes its shape without a provider.
        if name.starts_with("local/") && package.operations.is_empty() {
            return;
        }
        for target in targets {
            if let Some(reason) = self.target_refusals.get(*target) {
                issues.named(
                    "contract-module-target-unsupported",
                    pointer,
                    name,
                    format!(
                        "Remove `{name}` for `{target}` or choose a supported target. {reason}"
                    ),
                );
            }
        }
        let mut reached = BTreeSet::new();
        let mut refused_slices = BTreeSet::new();
        for operation in self
            .operations
            .iter()
            .filter(|op| package.operations.contains(op.operation.name.as_str()))
        {
            let slice_name = operation.slice.as_str();
            let first_visit = reached.insert(slice_name);
            if let Some(slice) = self.slices.get(&operation.slice) {
                if first_visit {
                    let mut refused_targets = 0usize;
                    for target in targets {
                        if let Some(reason) = slice.target_refusals.get(*target) {
                            refused_targets += 1;
                            issues.named(
                                "contract-module-target-unsupported",
                                pointer,
                                name,
                                format!(
                                    "Remove `{name}` slice `{slice_name}` for `{target}` or choose a supported target. {reason}"
                                ),
                            );
                        }
                    }
                    if !targets.is_empty() && refused_targets == targets.len() {
                        refused_slices.insert(slice_name);
                    }
                }
                if !refused_slices.contains(slice_name) {
                    for grant in &slice.grants {
                        match grant {
                            GrantSpec::Capability { name: access }
                                if name.starts_with("local/")
                                    && targets == ["web"]
                                    && matches!(access.as_str(), "fs.read" | "fs.write") =>
                            {
                                check_temporary_files(issues, manifest, access);
                            }
                            _ => check_grant(
                                issues,
                                name,
                                &operation.operation.name,
                                manifest,
                                grant,
                            ),
                        }
                    }
                }
            }
        }
        let config_path = format!("/config/{}", segment(name));
        if let Some(config) = manifest["config"][name].as_object() {
            let known: BTreeSet<_> = self
                .slices
                .values()
                .chain(self.target_requirements.values())
                .flat_map(|row| row.required_config_keys.iter().map(String::as_str))
                .collect();
            for key in config.keys().filter(|key| !known.contains(key.as_str())) {
                issues.unknown(key, known.iter().copied(), &config_path);
            }
        }
        // A module without operations (views and shapes) is used whole.
        if reached.is_empty() && !self.operations.is_empty() {
            return;
        }
        let active_reached: Vec<&str> = reached
            .into_iter()
            .filter(|slice| !refused_slices.contains(slice))
            .collect();
        if active_reached.is_empty() && !refused_slices.is_empty() {
            return;
        }
        let apple = targets.is_empty()
            || targets
                .iter()
                .any(|target| matches!(*target, "ios" | "macos" | "tvos"));
        let android = targets.is_empty() || targets.contains(&"android");
        for row in self.rows(active_reached.into_iter(), targets) {
            for key in &row.required_config_keys {
                if nonempty(&manifest["config"][name][key]).is_none() {
                    issues.named(
                        "manifest-config-missing",
                        format!("{config_path}/{}", segment(key)),
                        key,
                        format!("Set `{key}` for `{name}` to a nonempty string."),
                    );
                }
            }
            if apple {
                for permission in &row.usage_descriptions {
                    if nonempty(&manifest["apple"]["permissions"][permission]).is_none() {
                        issues.named(
                            "manifest-usage-description-missing",
                            format!("/apple/permissions/{}", segment(permission)),
                            permission,
                            format!("Write a nonempty usage description for `{permission}`."),
                        );
                    }
                }
            }
            if android {
                for permission in &row.android_permissions {
                    if nonempty(&manifest["permissions"][permission]).is_none() {
                        issues.named(
                            "manifest-android-permission-missing",
                            format!("/permissions/{}", segment(permission)),
                            permission,
                            format!(
                                "Declare the Android permission `{permission}` in permissions."
                            ),
                        );
                    }
                }
            }
        }
    }
}

fn check_temporary_files(issues: &mut Issues<'_>, manifest: &Value, name: &str) {
    use exact_grants::{GrantSet, Operation};
    let path = "app:/tmp".to_owned();
    let access = match name {
        "fs.read" => Operation::FsRead { path },
        _ => Operation::FsWrite { path },
    };
    let mut lines = manifest["grants"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    if !lines
        .any(|line| !line.contains('\n') && GrantSet::parse(line).is_ok_and(|g| g.permits(&access)))
    {
        issues.named(
            "manifest-grant-missing",
            "/grants/-",
            name,
            format!("Add `{name} app:/tmp` to grants."),
        );
    }
}

fn has_grant(manifest: &Value, name: &str) -> bool {
    manifest["grants"]
        .as_array()
        .is_some_and(|grants| grants.iter().any(|grant| grant == name))
}

fn check_grant(
    issues: &mut Issues<'_>,
    package: &str,
    called: &str,
    manifest: &Value,
    grant: &GrantSpec,
) {
    match grant {
        GrantSpec::Capability { name } => {
            if !has_grant(manifest, name) {
                issues.named(
                    "manifest-grant-missing",
                    "/grants/-",
                    name,
                    format!("Add `{name}` to grants."),
                );
            }
        }
        GrantSpec::UrlOrigin { capability, arg } | GrantSpec::PathPrefix { capability, arg } => {
            let scope = match grant {
                GrantSpec::UrlOrigin { .. } => "origin",
                _ => "path prefix",
            };
            issues.named("manifest-grant-scope-owed", "/grants/-", capability, format!(
                "Remove `{called}` from `{package}`: it requires a `{capability}` grant scoped by {scope} for `{arg}`. Manifest syntax for this scope is owed."
            ));
        }
    }
}

pub(crate) struct Issues<'a> {
    pub(crate) path: &'a Path,
    pub(crate) diagnostics: &'a mut Vec<PreflightDiagnostic>,
}

impl<'a> Issues<'a> {
    pub(crate) fn new(path: &'a Path, diagnostics: &'a mut Vec<PreflightDiagnostic>) -> Self {
        Self { path, diagnostics }
    }

    pub(crate) fn add(
        &mut self,
        code: &str,
        pointer: impl Into<String>,
        remedy: impl Into<String>,
    ) {
        self.push(code, pointer.into(), remedy.into(), None);
    }

    pub(crate) fn named(
        &mut self,
        code: &str,
        pointer: impl Into<String>,
        name: &str,
        remedy: impl Into<String>,
    ) {
        self.push(code, pointer.into(), remedy.into(), Some(name.into()));
    }

    fn push(&mut self, code: &str, pointer: String, remedy: String, name: Option<String>) {
        self.diagnostics.push(PreflightDiagnostic {
            code: code.into(),
            file: self.path.into(),
            pointer,
            remedy,
            name,
        });
    }

    pub(crate) fn unknown<'b>(
        &mut self,
        name: &str,
        known: impl Iterator<Item = &'b str> + Clone,
        pointer: &str,
    ) {
        let nearest = contract_syntax::suggestion(name, known);
        let remedy = nearest.map_or_else(
            || format!("Remove unknown key `{name}`."),
            |nearest| format!("Replace unknown key `{name}` with `{nearest}` or remove it."),
        );
        self.named(
            "manifest-unknown-key",
            format!("{pointer}/{}", segment(name)),
            name,
            remedy,
        );
    }
}

fn nonempty(value: &Value) -> Option<&str> {
    value.as_str().filter(|value| !value.trim().is_empty())
}

pub(crate) fn segment(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}
