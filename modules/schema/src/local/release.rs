//! Native update authority stored inside each signed artifact (LLP 1172.008.003 D6).
use super::*;
use crate::closure::{
    check_ota_containment, solve_closure, AppModulePlan, ArtifactKind, ArtifactPlan,
    ArtifactSurfaceSet, EmbedMode,
};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub target: Target,
    pub surface: ArtifactSurfaceSet,
    pub grants: BTreeSet<GrantSpec>,
    pub implementations: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub swift_pins: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub protocol_routes: BTreeMap<String, String>,
}

impl Release {
    pub const CAPABILITY_PREFIX: &'static str = "exact.module.v1.";

    /// Delivery compares sets, so hash each requirement separately. Removing a
    /// package drops its requirements without changing the remaining identities.
    pub fn delivery_capabilities(&self) -> BTreeSet<String> {
        let mut capabilities = BTreeSet::new();
        let mut add = |kind: &str, value: serde_json::Value| {
            let encoded = serde_json::json!([
                self.target,
                self.surface.artifact_kind,
                self.surface.artifact_id,
                kind,
                value
            ]);
            capabilities.insert(format!(
                "{}{:x}",
                Self::CAPABILITY_PREFIX,
                Sha256::digest(encoded.to_string())
            ));
        };
        for entry in &self.surface.entries {
            add("entry", serde_json::json!(entry));
        }
        for item in &self.implementations {
            add("provider", serde_json::json!(item));
        }
        for grant in &self.grants {
            add("grant", serde_json::json!(grant));
        }
        for item in &self.protocol_routes {
            add("route", serde_json::json!(item));
        }
        for item in &self.swift_pins {
            add("pin", serde_json::json!(item));
        }
        capabilities
    }

    /// A candidate can drop a package or use a public sibling. Native changes
    /// always require a fresh artifact, even with an unchanged public schema.
    pub fn check(&self, candidate: &Self) -> Result<(), String> {
        let id = &self.surface.artifact_id;
        if self.target == Target::Web {
            return Err("web providers require a new immutable publication".into());
        }
        if candidate.target != self.target {
            return Err(format!("{id}: target changed"));
        }
        check_ota_containment(
            std::slice::from_ref(&self.surface),
            std::slice::from_ref(&candidate.surface),
        )
        .map_err(|errors| format!("{id}: {}", errors[0].reason))?;
        if let Some(grant) = candidate.grants.difference(&self.grants).next() {
            return Err(format!("{id}: new grant {grant:?} requires a new binary"));
        }
        for (scheme, route) in &candidate.protocol_routes {
            if self.protocol_routes.get(scheme) != Some(route) {
                return Err(format!(
                    "{id}: changed protocol handler for {scheme} requires a new binary"
                ));
            }
        }
        for (identity, digest) in &candidate.swift_pins {
            if self.swift_pins.get(identity) != Some(digest) {
                return Err(format!(
                    "{id}: changed Swift dependency {identity} requires a new binary"
                ));
            }
        }
        for pkg in candidate
            .surface
            .entries
            .iter()
            .map(|e| &e.package_id)
            .chain(candidate.implementations.keys())
        {
            let hash = candidate
                .implementations
                .get(pkg)
                .ok_or_else(|| format!("{id}: no implementation for {pkg}"))?;
            if self.implementations.get(pkg) != Some(hash) {
                return Err(format!(
                    "{id}: changed {pkg} implementation requires a new binary"
                ));
            }
        }
        Ok(())
    }
}

/// App navigation owns cold entries. A scheme never chooses a pending
/// provider call. Distribution-only and browser roles require separate builds.
pub fn protocol_routes(app: &Path) -> Result<BTreeMap<String, String>, String> {
    let path = app.join("app.json");
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(BTreeMap::new());
    }
    let manifest: Value =
        serde_json::from_slice(&fs::read(child(app, "app.json")?).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let mut schemes = BTreeSet::new();
    let mut routes = BTreeMap::new();
    let Some(handlers) = manifest.get("protocol_handlers") else {
        return Ok(routes);
    };
    for (i, handler) in handlers
        .as_array()
        .ok_or("app.json protocol_handlers must be an array")?
        .iter()
        .enumerate()
    {
        let invalid = || {
            format!("app.json protocol_handlers[{i}]: use a unique scheme and an absolute app path with one %s")
        };
        let scheme = handler["protocol"]
            .as_str()
            .ok_or_else(invalid)?
            .to_ascii_lowercase();
        let url = handler["url"].as_str().ok_or_else(invalid)?;
        if !valid_scheme(&scheme)
            || !schemes.insert(scheme.clone())
            || !url.starts_with('/')
            || url.starts_with("//")
            || url.matches("%s").count() != 1
            || url.contains(['#', '\\', '\u{2028}', '\u{2029}'])
            || url.chars().any(char::is_control)
        {
            return Err(invalid());
        }
        let archive_only = handler
            .get("distribution_only")
            .map(|v| v.as_bool().ok_or_else(invalid))
            .transpose()?
            .unwrap_or(false);
        if !archive_only && !matches!(scheme.as_str(), "http" | "https") {
            routes.insert(scheme, url.to_owned());
        }
    }
    Ok(routes)
}

fn implementation(
    app: &Path,
    id: &str,
    target: Target,
    files: Vec<PathBuf>,
) -> Result<String, String> {
    let mut digest = Sha256::new();
    let root = Path::new("modules").join(slug(id)?);
    let provider = root.join(target.as_str());
    let shared = root.join("apple");
    for file in files {
        let path = file.strip_prefix(app).map_err(|e| e.to_string())?;
        if !path.starts_with(&provider) && !(target.is_apple() && path.starts_with(&shared)) {
            continue;
        }
        let name = path
            .to_str()
            .ok_or("module path is not UTF-8")?
            .replace('\\', "/");
        digest.update((name.len() as u64).to_be_bytes());
        digest.update(name.as_bytes());
        if target == Target::Macos && file.is_symlink() {
            let link = mac_framework_alias(&file)?;
            digest.update(b"framework-alias\0");
            digest.update(Sha256::digest(link.as_os_str().as_encoded_bytes()));
        } else {
            let bytes = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            digest.update(Sha256::digest(bytes));
        }
    }
    Ok(format!("{:x}", digest.finalize()))
}

// SwiftPM locks the combined graph once. Dropping a library may remove
// its pins, but cannot change the identity or revision of any surviving pin.
fn swift_pins(app: &Path) -> Result<BTreeMap<String, String>, String> {
    let path = child(&app.join("modules"), "Package.resolved")?;
    let doc: Value = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut pins = BTreeMap::new();
    for pin in doc["pins"]
        .as_array()
        .ok_or("Package.resolved: expected SwiftPM v2 or v3 pins")?
    {
        let id = pin["identity"]
            .as_str()
            .ok_or("missing Swift package identity")?;
        let digest =
            crate::digest::sha256_hex(&serde_json::to_vec(pin).map_err(|e| e.to_string())?);
        if pins.insert(id.to_lowercase(), digest).is_some() {
            return Err(format!("duplicate Swift pin {id}"));
        }
    }
    Ok(pins)
}

pub(super) fn release_for(
    app: &Path,
    target: Target,
    artifact: &str,
    packages: &[&str],
) -> Result<Release, String> {
    let app = app.canonicalize().map_err(|e| e.to_string())?;
    let mut schemas = Vec::new();
    let mut implementations = BTreeMap::new();
    let mut slices = vec![];
    let mut uses_swift_sdk = false;
    let mut protocol_routes = protocol_routes(&app)?;
    for id in packages {
        let (unit, files) = Workspace::read_inputs(&app, id, &[target])?;
        if target.is_apple() {
            let sdk = app
                .join("modules")
                .join(slug(id)?)
                .join(target.as_str())
                .join("SDK");
            uses_swift_sdk |= files.iter().any(|file| file.starts_with(&sdk));
        }
        let pkg = id.to_string();
        let mut implementation = implementation(&app, id, target, files)?;
        let grants = &unit.schema.slices[0].grants;
        if target == Target::Linux && !grants.is_empty() {
            linux_access(&unit.schema)?;
            let manifest: Value = serde_json::from_slice(
                &fs::read(child(&app, "app.json")?).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            for grant in grants {
                approved_capability(&manifest, id, grant)?;
            }
        }
        if target.is_apple() && !grants.is_empty() {
            let approvals = apple_access(&app, id, target, grants)?;
            for scheme in &approvals.schemes {
                protocol_routes.remove(scheme);
            }
            let bytes =
                serde_json::to_vec(&(implementation, approvals)).map_err(|e| e.to_string())?;
            implementation = crate::digest::sha256_hex(&bytes);
        }
        let projection = serde_json::to_vec(&(implementation, unit.defaults, unit.origins))
            .map_err(|e| e.to_string())?;
        implementations.insert(pkg.clone(), crate::digest::sha256_hex(&projection));
        slices.push((pkg, "core".to_string()));
        schemas.push(unit.schema);
    }
    let swift_pins = if uses_swift_sdk && app.join("modules/Package.resolved").exists() {
        swift_pins(&app)?
    } else {
        BTreeMap::new()
    };
    let plan = AppModulePlan {
        app_id: artifact.into(),
        target,
        profile: DistributionProfile::Direct,
        embed_mode: EmbedMode::Standalone,
        selected_providers: Default::default(),
        config_values: Default::default(),
        acknowledged_privileged: Default::default(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: artifact.into(),
            reached_symbols: vec![],
            link_ahead_slices: slices,
            opted_in_activation_roots: vec![],
        }],
    };
    let mut result =
        solve_closure(&schemas.iter().collect::<Vec<_>>(), &plan).map_err(|e| e[0].to_string())?;
    let surface = result
        .artifact_surfaces
        .pop()
        .ok_or("missing app surface")?;
    Ok(Release {
        target,
        surface,
        grants: result.grants,
        implementations,
        swift_pins,
        protocol_routes,
    })
}

/// No release record and no file for apps without a selected local provider.
pub fn release(
    app: &Path,
    plan: &exact_plan::Plan,
    target: Target,
) -> Result<Option<Vec<u8>>, String> {
    if !plan
        .package_extensions()
        .values()
        .any(|pkg| pkg.starts_with("local/"))
    {
        return Ok(None);
    }
    let record = inspect(app, plan, target)?;
    serde_json::to_vec_pretty(&record)
        .map(Some)
        .map_err(|e| e.to_string())
}

/// The empty candidate remains inspectable when an update removes its last use.
pub fn inspect(app: &Path, plan: &exact_plan::Plan, target: Target) -> Result<Release, String> {
    let packages = plan
        .package_extensions()
        .into_values()
        .filter(|pkg| pkg.starts_with("local/"))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let manifest: Value =
        serde_json::from_slice(&fs::read(child(app, "app.json")?).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let id = manifest["app"]["id"]
        .as_str()
        .or_else(|| manifest["id"].as_str())
        .ok_or("local modules need an app.id for a release")?;
    release_for(app, target, id, &packages)
}
