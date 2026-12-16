//! App-owned, single-slice module interfaces (LLP 1172.008.003 D1–D3).
use super::*;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

mod apple;
pub use apple::{apple_access, AppleAccess};
mod linux;
pub use linux::{linux_access, LinuxAccess};
mod parse;
mod release;
#[cfg(test)]
use release::release_for;
pub use release::{inspect, protocol_routes, release, Release};

fn valid_scheme(scheme: &str) -> bool {
    scheme
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphabetic)
        && scheme
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'.' | b'-'))
}

/// A Kotlin package segment may need quoting even for a valid module slug.
pub fn kotlin_package(slug: &str) -> String {
    let ident = slug.replace('-', "_");
    match ident.as_str() {
        "as" | "break" | "class" | "continue" | "do" | "else" | "false" | "for" | "fun" | "if"
        | "in" | "interface" | "is" | "null" | "object" | "package" | "return" | "super"
        | "this" | "throw" | "true" | "try" | "typealias" | "typeof" | "val" | "var" | "when"
        | "while" => format!("exact.local.`{ident}`"),
        _ => format!("exact.local.{ident}"),
    }
}
#[cfg(test)]
mod tests;

struct Interface {
    schema: ModuleSchema,
    origins: BTreeMap<String, String>,
    defaults: BTreeMap<String, BTreeMap<String, Value>>,
}

/// Map a local export to a host tag without collisions between hyphenated slugs.
pub fn view_tag(id: &str, declared: &str) -> String {
    let slug = id.strip_prefix("local/").unwrap_or(id);
    format!("local-s{}-{slug}-{declared}", slug.len())
}

pub fn slug(id: &str) -> Result<&str, String> {
    id.strip_prefix("local/")
        .filter(|s| s.split('-').all(is_slug))
        .ok_or_else(|| format!("invalid local module {id:?}, expected local/<lowercase-slug>"))
}

fn approved_capability<'a>(
    manifest: &Value,
    id: &str,
    grant: &'a GrantSpec,
) -> Result<&'a String, String> {
    let GrantSpec::Capability { name } = grant else {
        return Err(format!("{id} requires an unsupported scoped grant"));
    };
    if !manifest["grants"]
        .as_array()
        .is_some_and(|items| items.iter().any(|v| v == name))
    {
        return Err(format!(
            "Add {name} to app.json grants before selecting {id}"
        ));
    }
    Ok(name)
}

fn listed(manifest: &Value, id: &str) -> bool {
    match &manifest["packages"] {
        Value::Array(ids) => ids.iter().any(|v| v.as_str() == Some(id)),
        Value::Object(map) => map.contains_key(id),
        _ => false,
    }
}

fn child(base: &Path, name: &str) -> Result<PathBuf, String> {
    let next = base.join(name);
    let info = next
        .symlink_metadata()
        .map_err(|e| format!("{}: {e}", next.display()))?;
    if info.is_symlink() || !(info.is_dir() || info.is_file()) {
        return Err(format!(
            "{}: expected a regular file or directory inside the app",
            next.display()
        ));
    }
    Ok(next)
}

// A versioned Mac framework exposes its current contents through a fixed set of
// relative aliases. Walk the real version directories once and pin the alias
// destinations separately, even when two versions have identical bytes.
pub fn mac_framework_alias(path: &Path) -> Result<PathBuf, String> {
    let invalid = || format!("{}: invalid versioned framework alias", path.display());
    let dir = path.parent().ok_or_else(invalid)?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(invalid)?;
    let current = name == "Current" && dir.ends_with("Versions");
    let framework = if current {
        dir.parent().ok_or_else(invalid)?
    } else {
        dir
    };
    let stem = framework
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_suffix(".framework"))
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)?;
    let versions = child(framework, "Versions")?;
    let version = versions
        .join("Current")
        .read_link()
        .map_err(|_| invalid())?;
    let key = version
        .to_str()
        .filter(|key| !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric()))
        .ok_or_else(invalid)?;
    let physical = child(&versions, key)?;
    if !physical.is_dir() {
        return Err(invalid());
    }
    if current {
        return Ok(version);
    }
    if name != stem && !matches!(name, "Resources" | "Headers" | "PrivateHeaders" | "Modules") {
        return Err(invalid());
    }
    let alias = path.read_link().map_err(|_| invalid())?;
    if alias.as_os_str() != Path::new("Versions/Current").join(name).as_os_str()
        || child(&physical, name)?.is_file() != (name == stem)
    {
        return Err(invalid());
    }
    Ok(alias)
}

fn tree_inputs(
    dir: &Path,
    name: &str,
    consulted: &mut BTreeSet<PathBuf>,
    depth: u8,
    target: Target,
) -> Result<(), String> {
    let generated = match target {
        Target::Android => depth == 1 && matches!(name, "build" | ".gradle" | ".kotlin"),
        Target::Web => name == "node_modules",
        _ => matches!(name, ".build" | ".swiftpm"),
    };
    if name == ".git" || generated {
        return Ok(());
    }
    if depth >= 64 {
        return Err(format!(
            "provider input path is too deep under {}",
            dir.display()
        ));
    }
    let candidate = dir.join(name);
    if target == Target::Macos && matches!(depth, 3 | 4) && candidate.is_symlink() {
        let framework = if depth == 3 {
            dir
        } else {
            dir.parent().unwrap_or(dir)
        };
        if framework
            .parent()
            .is_some_and(|p| p.ends_with("macos/Frameworks/macosx"))
        {
            mac_framework_alias(&candidate)?;
            consulted.insert(candidate);
            return Ok(());
        }
    }
    let path = child(dir, name)?;
    if path.is_file() {
        consulted.insert(path);
        return Ok(());
    }
    for entry in path.read_dir().map_err(|e| e.to_string())? {
        let name = entry
            .map_err(|e| e.to_string())?
            .file_name()
            .into_string()
            .map_err(|_| "non-UTF-8 provider file")?;
        tree_inputs(&path, &name, consulted, depth + 1, target)?;
    }
    Ok(())
}

fn source_files(
    root: &Path,
    target: Target,
    consulted: &mut BTreeSet<PathBuf>,
) -> Result<Vec<String>, String> {
    let mut paths = provider_files(root, target, target.as_str(), consulted)?;
    if matches!(target, Target::Ios | Target::Macos) {
        paths.extend(provider_files(root, target, "apple", consulted)?);
        let mut names = BTreeSet::new();
        for source in &paths {
            if !names.insert(Path::new(source).file_name()) {
                return Err(format!(
                    "duplicate Swift filename {source:?} in shared and platform sources"
                ));
            }
        }
        let modules = root.parent().ok_or("missing modules directory")?;
        if !paths.is_empty() && modules.join("Package.resolved").exists() {
            consulted.insert(child(modules, "Package.resolved")?);
        }
    }
    paths.sort();
    Ok(paths)
}

fn provider_files(
    root: &Path,
    target: Target,
    folder: &str,
    consulted: &mut BTreeSet<PathBuf>,
) -> Result<Vec<String>, String> {
    if !root.join(folder).try_exists().map_err(|e| e.to_string())? {
        return Ok(vec![]);
    }
    let dir = child(root, folder)?;
    let mut paths = vec![];
    for entry in dir
        .read_dir()
        .map_err(|e| format!("{}: {e}", dir.display()))?
    {
        let file = entry.map_err(|e| e.to_string())?;
        let name = file
            .file_name()
            .into_string()
            .map_err(|_| "provider file name must be UTF-8")?;
        let pick = match target {
            Target::Web => matches!(name.as_str(), "index.js" | "index.mjs" | "index.ts"),
            Target::Android => name.ends_with(".kt"),
            Target::Linux if name == "lib.rs" => true,
            Target::Linux => {
                return Err(format!(
                    "{}: Linux providers take only lib.rs, found {name:?}",
                    dir.display()
                ));
            }
            Target::Windows | Target::Tvos => false,
            _ => name.ends_with(".swift"),
        };
        if (folder != "apple"
            && matches!(target, Target::Ios | Target::Macos)
            && matches!(
                name.as_str(),
                "SDK" | "Frameworks" | "Resources" | "Package.resolved"
            ))
            || target == Target::Web
            || (target == Target::Android && name == "SDK")
        {
            tree_inputs(&dir, &name, consulted, 0, target)?;
        }
        if target == Target::Android
            && (name == "AndroidManifest.xml" || name.ends_with(".aar") || name.ends_with(".jar"))
        {
            let path = child(&dir, &name)?;
            if !path.is_file() {
                return Err(format!("invalid Android input {name:?}"));
            }
            consulted.insert(path);
        }
        if pick {
            if !child(&dir, &name)?.is_file() || name.contains(['\n', '\r', '\\']) {
                return Err(format!("invalid provider source {name:?}"));
            }
            paths.push(format!("{folder}/{name}"));
        }
    }
    if target == Target::Web && paths.len() > 1 {
        return Err(format!("{}: select one web entry file", dir.display()));
    }
    Ok(paths)
}

fn add_sources(
    root: &Path,
    targets: &[Target],
    schema: &mut ModuleSchema,
    consulted: &mut BTreeSet<PathBuf>,
) -> Result<(), String> {
    let provider = &mut schema.providers[0];
    for target in Target::ALL {
        let mut refusal = None;
        // A declaration lists every host. Preserve a broken adapter's
        // diagnostic there until the corresponding target is selected.
        let files = if targets.contains(&target) {
            match source_files(root, target, consulted) {
                Ok(files) => files,
                Err(reason) if targets.len() > 1 => {
                    refusal = Some(reason);
                    vec![]
                }
                Err(reason) => return Err(reason),
            }
        } else {
            vec![]
        };
        let binding = files.first().cloned();
        let supported = binding.is_some();
        provider.targets.push(TargetSupport {
            target,
            supported,
            min_os: None,
            binding,
            refusal_reason: refusal.or_else(|| {
                (!supported).then(|| {
                    format!(
                        "{} needs a {} implementation under modules/{}/{}/",
                        schema.package_id,
                        target.as_str(),
                        &schema.package_id[6..],
                        target.as_str()
                    )
                })
            }),
            predicates: vec![],
            receipt_class: ReceiptClass::Unattended,
        });
        if supported {
            provider.default_for_targets.push(target);
            consulted.extend(files.iter().map(|name| root.join(name)));
            schema.slices[0]
                .contributions
                .push(BundleContribution::AdapterSources {
                    target,
                    paths: files,
                });
        }
    }
    Ok(())
}

struct Workspace {
    app: PathBuf,
    manifest: Value,
    stack: Vec<String>,
    consulted: BTreeSet<PathBuf>,
    cache: BTreeMap<String, Interface>,
}

fn references<'a>(ty: &'a TypeRef, out: &mut Vec<&'a str>) {
    match ty {
        TypeRef::Named { name } => out.push(name),
        TypeRef::List { item, .. } => references(item, out),
        TypeRef::Option { inner } => references(inner, out),
        _ => (),
    }
}

fn import_shapes(dst: &mut Interface, src: &Interface, name: &str) -> Result<(), String> {
    let mut todo = vec![name];
    let mut seen = BTreeSet::new();
    while let Some(n) = todo.pop() {
        if !seen.insert(n) {
            continue;
        }
        let shape = src
            .schema
            .shapes
            .iter()
            .find(|s| s.name == n)
            .ok_or_else(|| format!("{} exports no type {n}", src.schema.package_id))?;
        let origin = src.origins.get(n).unwrap_or(&src.schema.package_id);
        if let Some(existing) = dst.schema.shapes.iter().find(|s| s.name == n) {
            if existing != shape || dst.origins.get(n) != Some(origin) {
                return Err(format!("ambiguous type {n}"));
            }
        } else {
            dst.schema.shapes.push(shape.clone());
            dst.origins.insert(n.to_owned(), origin.clone());
        }
        for f in &shape.fields {
            references(&f.ty, &mut todo)
        }
    }
    Ok(())
}

impl Workspace {
    fn read(app: &Path, id: &str) -> Result<(Interface, Vec<PathBuf>), String> {
        Self::read_inputs(app, id, &Target::ALL)
    }
    fn read_inputs(
        app: &Path,
        id: &str,
        targets: &[Target],
    ) -> Result<(Interface, Vec<PathBuf>), String> {
        let app = app.canonicalize().map_err(|e| e.to_string())?;
        let file = child(&app, "app.json")?;
        let manifest = serde_json::from_slice(&fs::read(&file).map_err(|e| e.to_string())?)
            .map_err(|e| format!("app.json: {e}"))?;
        let mut ws = Workspace {
            app,
            manifest,
            stack: vec![],
            consulted: BTreeSet::new(),
            cache: BTreeMap::new(),
        };
        ws.visit(id)?;
        let mut unit = ws.cache.remove(id).unwrap();
        let root = ws.app.join("modules").join(slug(id)?);
        if !targets.is_empty() {
            unit.schema.providers[0].targets.clear();
            add_sources(&root, targets, &mut unit.schema, &mut ws.consulted)?;
        }
        unit.schema.validate().map_err(|errors| {
            format!("{}: {}", root.join("module.contract").display(), errors[0])
        })?;
        Ok((unit, ws.consulted.into_iter().collect()))
    }

    fn visit(&mut self, id: &str) -> Result<(), String> {
        if self.cache.contains_key(id) {
            return Ok(());
        }
        let slug = slug(id)?;
        if !listed(&self.manifest, id) {
            return Err(format!("app.json: add {id} to packages"));
        }
        if self.stack.iter().any(|p| p == id) {
            return Err(format!(
                "module import cycle: {} -> {id}",
                self.stack.join(" -> ")
            ));
        }
        if self.stack.len() >= 64 {
            return Err("module type import depth exceeds 64".into());
        }
        self.stack.push(id.to_string());
        let root = child(&child(&self.app, "modules")?, slug)?;
        let file = child(&root, "module.contract")?;
        self.consulted.insert(file.clone());
        let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let (mut unit, uses) =
            parse::read(&text, id).map_err(|e| format!("{}: {e}", file.display()))?;
        for import in uses {
            self.visit(&import.path)?;
            let other = &self.cache[&import.path];
            for n in import.names {
                if n.alias.is_some() {
                    return Err(format!(
                        "{}: use the original type name {}",
                        file.display(),
                        n.name
                    ));
                }
                import_shapes(&mut unit, other, &n.name)
                    .map_err(|e| format!("{}: {e}", file.display()))?;
            }
        }
        for target in Target::ALL {
            unit.schema.providers[0].targets.push(TargetSupport {
                target,
                supported: false,
                min_os: None,
                binding: None,
                refusal_reason: Some("interface only".into()),
                predicates: vec![],
                receipt_class: ReceiptClass::Unattended,
            });
        }
        unit.schema
            .validate()
            .map_err(|errors| format!("{}: {}", file.display(), errors[0]))?;
        self.stack.pop();
        self.cache.insert(id.into(), unit);
        Ok(())
    }
}

/// Read and validate types and exports independently of the installed SDKs.
pub fn interface(app: &Path, package_id: &str) -> Result<ModuleSchema, String> {
    Workspace::read_inputs(app, package_id, &[]).map(|(unit, _)| unit.schema)
}

/// Public compiler declaration. Provider source is compiled separately by its target.
pub fn declaration(app: &Path, package_id: &str) -> Result<String, String> {
    let (unit, _) = Workspace::read(app, package_id)?;
    let mut doc: Value = serde_json::from_str(&export::export_declaration_json(&unit.schema)?)
        .map_err(|e| e.to_string())?;
    doc["shapeOrigins"] = serde_json::json!(unit.origins);
    for (tag, props) in unit.defaults {
        doc["views"][tag]["defaults"] = serde_json::json!(props);
    }
    for v in &unit.schema.published_values {
        doc["publishedValues"][&v.name] = serde_json::json!(v);
    }
    serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())
}

/// Includes the imported interfaces even for type-only dependencies.
pub fn inputs(app: &Path, package_id: &str) -> Result<Vec<PathBuf>, String> {
    Workspace::read(app, package_id).map(|(_, files)| files)
}

/// Record only permissions explicitly approved by the app, before manifest merging.
pub fn android_permissions(
    app: &Path,
    schema: &mut ModuleSchema,
    permissions: &[String],
) -> Result<(), String> {
    if permissions.is_empty() {
        return Ok(());
    }
    let file = child(app, "app.json")?;
    let manifest: Value = serde_json::from_slice(&fs::read(file).map_err(|e| e.to_string())?)
        .map_err(|e| format!("app.json: {e}"))?;
    let allowed = manifest["android"]["permissions"].as_array();
    for name in permissions {
        if name.is_empty() || !allowed.is_some_and(|a| a.iter().any(|v| v.as_str() == Some(name))) {
            return Err(format!(
                "{} requires {name} in app.json android.permissions",
                schema.package_id
            ));
        }
    }
    let slice = schema
        .slices
        .first_mut()
        .ok_or("missing app capability slice")?;
    for name in permissions {
        let contribution = BundleContribution::AndroidPermission { name: name.clone() };
        if !slice.contributions.contains(&contribution) {
            slice.contributions.push(contribution);
        }
    }
    Ok(())
}

pub fn load(app: &Path, package_id: &str, target: Target) -> Result<ModuleSchema, String> {
    let (unit, _) = Workspace::read_inputs(app, package_id, &[target])?;
    let support = unit.schema.providers[0]
        .targets
        .iter()
        .find(|t| t.target == target)
        .unwrap();
    if let Some(reason) = support.refusal_for_slice("core") {
        return Err(reason);
    }
    Ok(unit.schema)
}
