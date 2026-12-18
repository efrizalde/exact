//! Canonical `app.json` `worlds` parser and per-app Android world-table crate
//! generator (`LLP 1225.001` D2).
//!
//! Ensures an Android hybrid APK links only the single world crate declared by
//! `app.json`'s `"worlds": {"world": "<package>"}` (zero cross-world `drift` or
//! `greybox` leakage in `apps/plant-life`) and fails closed on missing `"world"`
//! keys, extra world keys, or malformed `worlds` declarations.

use crate::Result;
use std::fs;
use std::path::{Path, PathBuf};

/// Reserved crate name for the generated Android world table.
pub const TABLE_PACKAGE: &str = "exact-android-world-table";

/// Parsed single-world declaration from an app's `app.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldSpec {
    /// Cargo package name declared in `app.json` (e.g. `"exact-game-plant-life"`).
    pub package: String,
    /// Canonical Android world stem and shader asset stem (e.g. `"plant-life"`).
    pub stem: String,
}

/// Generated per-app Android world-table crate location and resolved world spec.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedWorldTable {
    pub spec: WorldSpec,
    pub package_dir: PathBuf,
    pub manifest: PathBuf,
    pub baker: Baker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Baker {
    Shaders,
    Assets,
    Standalone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorldPackage {
    pub spec: WorldSpec,
    pub dir: PathBuf,
    pub baker: Baker,
    pub dependencies: Vec<String>,
    capabilities: bool,
}

impl WorldPackage {
    pub fn verify_command(
        &self,
        cmd: &mut std::process::Command,
        shaders: &Path,
        assets: Option<&Path>,
    ) {
        cmd.args(["run", "--offline", "--locked", "--manifest-path"])
            .arg(self.dir.join("Cargo.toml"))
            .args(["-p", &self.spec.package])
            .args(["--example", "bake_shaders", "--", "--verify", "vulkan"])
            .arg(shaders);
        if let Some(path) = assets {
            cmd.arg("--assets").arg(path);
        }
    }
}

/// Derive the canonical Android world/shader stem from a Cargo package name:
/// strip the `exact-game-` prefix if present, otherwise keep the package name.
pub fn world_stem(package: &str) -> Result<String> {
    let trimmed = package.trim();
    if !valid_cargo_package(trimmed) {
        return Err(format!(
            "invalid world package name {package:?}; use an ASCII Cargo package name"
        ));
    }
    let stem = trimmed.strip_prefix("exact-game-").unwrap_or(trimmed);
    if stem.is_empty() {
        return Err(format!(
            "world package {package:?} produces an invalid shader/world stem {stem:?}"
        ));
    }
    Ok(stem.to_string())
}

fn valid_cargo_package(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Parse an app's `app.json` `"worlds"` section with strict fail-closed semantics:
/// - Absent, `null`, or `{}` -> `Ok(None)` (UI-only app, 0 B world cost).
/// - Single entry `{"world": "<package>"}` -> `Ok(Some(WorldSpec))`.
/// - Any non-object value, non-`"world"` key, multiple entries, empty string,
///   or non-string value -> `Err(...)`.
pub fn parse_worlds_value(value: &serde_json::Value) -> Result<Option<WorldSpec>> {
    let Some(worlds) = value.get("worlds") else {
        return Ok(None);
    };
    if worlds.is_null() {
        return Ok(None);
    }
    let Some(map) = worlds.as_object() else {
        return Err(format!(
            "app.json `worlds` must be a JSON object mapping \"world\" to a package name, got {worlds}"
        ));
    };
    if map.is_empty() {
        return Ok(None);
    }
    if map.len() > 1 {
        let keys: Vec<&str> = map.keys().map(String::as_str).collect();
        return Err(format!(
            "Android embedded apps support at most one surface named \"world\" (rules/DEFERRED.md); found worlds keys {keys:?}"
        ));
    }
    let (key, raw_val) = map.iter().next().expect("non-empty map");
    if key != "world" {
        return Err(format!(
            "unsupported Android worlds key {key:?}; Android embedded apps require sole surface key \"world\""
        ));
    }
    let Some(package) = raw_val.as_str() else {
        return Err(format!(
            "app.json `worlds.world` must be a package name string, got {raw_val}"
        ));
    };
    let trimmed = package.trim();
    if trimmed.is_empty() {
        return Err("app.json `worlds.world` must not be empty".into());
    }
    let stem = world_stem(trimmed)?;
    Ok(Some(WorldSpec {
        package: trimmed.to_string(),
        stem,
    }))
}

/// Read and parse `<app-dir>/app.json`'s `"worlds"` declaration.
pub fn parse_app_worlds(app_dir: &Path) -> Result<Option<WorldSpec>> {
    let app_json = app_dir.join("app.json");
    if !app_json.is_file() {
        return Ok(None);
    }
    let text =
        fs::read_to_string(&app_json).map_err(|e| format!("read {}: {e}", app_json.display()))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("parse {}: {e}", app_json.display()))?;
    parse_worlds_value(&value)
}

fn read_toml(path: &Path) -> Result<toml::Value> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("parse {}: {e}", path.display()))
}

fn package_name(doc: &toml::Value) -> Option<&str> {
    doc.get("package")?.get("name")?.as_str()
}

fn dependencies(doc: &toml::Value) -> impl Iterator<Item = (&str, &toml::Value)> {
    doc.get("dependencies")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .map(|(key, entry)| {
            let name = entry
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(key);
            (name, entry)
        })
}

fn package_dir(workspace: &Path, app: Option<&Path>, package: &str) -> Result<PathBuf> {
    if let Some(app) = app.filter(|dir| dir.join("Cargo.toml").is_file()) {
        let doc = read_toml(&app.join("Cargo.toml"))?;
        if package_name(&doc) == Some(package) {
            return Ok(app.to_owned());
        }
        for (name, entry) in dependencies(&doc) {
            if name == package {
                if let Some(path) = entry.get("path").and_then(toml::Value::as_str) {
                    return Ok(app.join(path));
                }
            }
        }
    }
    let game = workspace.join("game");
    let doc = read_toml(&game.join("Cargo.toml"))?;
    let members = doc
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(toml::Value::as_array)
        .ok_or("missing workspace members in game/Cargo.toml")?;
    for path in members.iter().filter_map(toml::Value::as_str) {
        let dir = game.join(path);
        if read_toml(&dir.join("Cargo.toml")).is_ok_and(|d| package_name(&d) == Some(package)) {
            return Ok(dir);
        }
    }
    Err(format!(
        "world package {package:?} was not found in app Cargo.toml or game/Cargo.toml"
    ))
}

fn has_baker(dir: &Path, doc: &toml::Value) -> bool {
    let example = doc
        .get("example")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .find(|e| e.get("name").and_then(toml::Value::as_str) == Some("bake_shaders"));
    if let Some(path) = example
        .and_then(|e| e.get("path"))
        .and_then(toml::Value::as_str)
    {
        return dir.join(path).is_file();
    }
    let auto = doc["package"]
        .get("autoexamples")
        .and_then(toml::Value::as_bool);
    (example.is_some() || auto != Some(false))
        && (dir.join("examples/bake_shaders.rs").is_file()
            || dir.join("examples/bake_shaders/main.rs").is_file())
}

pub(crate) fn resolve_world(
    workspace: &Path,
    app: Option<&Path>,
    spec: WorldSpec,
) -> Result<WorldPackage> {
    let package = &spec.package;
    if package == TABLE_PACKAGE {
        return Err(format!(
            "world package name {package:?} is reserved for the generated Android world table"
        ));
    }
    let source = package_dir(workspace, app, package)?;
    let dir = source
        .canonicalize()
        .map_err(|e| format!("resolve world {package} at {}: {e}", source.display()))?;
    let doc = read_toml(&dir.join("Cargo.toml")).map_err(|e| format!("world {package}: {e}"))?;
    if package_name(&doc) != Some(package) {
        return Err(format!(
            "{} must declare package {package}",
            dir.join("Cargo.toml").display()
        ));
    }
    let world = doc["package"]
        .get("metadata")
        .and_then(|m| m.get("exact"))
        .and_then(|m| m.get("world"));
    let flag = |key: &str| match world.and_then(|w| w.get(key)) {
        None => Ok(false),
        Some(toml::Value::Boolean(b)) => Ok(*b),
        Some(_) => Err(format!(
            "world {package} needs a boolean for [package.metadata.exact.world].{key}"
        )),
    };
    // Drift's specification lives in the standalone Android host.
    let baker = if world.is_none() && dir == workspace.join("game/fixtures/drift") {
        Baker::Standalone
    } else {
        let renderer = world
            .and_then(|w| w.get("renderer"))
            .and_then(toml::Value::as_str);
        if renderer != Some("baked") {
            return Err(format!(
                "Android world {package} requires renderer = \"baked\" in [package.metadata.exact.world]"
            ));
        }
        if !has_baker(&dir, &doc) {
            return Err(format!(
                "world {package} needs a bake_shaders example. Add examples/bake_shaders.rs using exact-game-bake"
            ));
        }
        if flag("assets")? {
            Baker::Assets
        } else {
            Baker::Shaders
        }
    };
    let dependencies = dependencies(&doc)
        .filter(|(_, dep)| dep.get("optional").and_then(toml::Value::as_bool) != Some(true))
        .map(|(name, _)| name.to_owned())
        .collect();
    let capabilities = flag("capabilities")?;
    Ok(WorldPackage {
        spec,
        dir,
        baker,
        dependencies,
        capabilities,
    })
}

/// Generate the per-app surface library for the single declared world.
pub fn generate_world_table(
    workspace: &Path,
    app_dir: &Path,
    out_dir: &Path,
) -> Result<Option<GeneratedWorldTable>> {
    let Some(spec) = parse_app_worlds(app_dir)? else {
        return Ok(None);
    };
    let ws_canon = workspace
        .canonicalize()
        .map_err(|e| format!("canonicalize workspace {}: {e}", workspace.display()))?;
    let WorldPackage {
        spec,
        dir: package_dir,
        baker,
        capabilities,
        ..
    } = resolve_world(&ws_canon, Some(app_dir), spec)?;
    let crate_ident = spec.package.replace('-', "_");
    let stem_lit =
        serde_json::to_string(&spec.stem).map_err(|e| format!("format stem literal: {e}"))?;

    let src_dir = out_dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| format!("create {}: {e}", src_dir.display()))?;

    let cargo_toml = format!(
        r#"[workspace]

[package]
name = "{TABLE_PACKAGE}"
version = "0.1.0"
edition = "2021"
publish = false

[lib]
name = "exact_surface"
crate-type = ["cdylib"]

[dependencies]
exact-game-android = {{ path = {game_android:?} }}
exact-game-android-surface-ffi = {{ path = {surface_ffi:?} }}
exact-game-host = {{ path = {game_host:?} }}
exact-gpu-vulkan = {{ path = {gpu_vulkan:?}, features = ["frame-pacing"] }}
{pkg} = {{ path = {pkg_dir:?} }}

[lints.rust]
unexpected_cfgs = {{ level = "warn", check-cfg = ['cfg(exact_baked_shaders)'] }}

[profile.release]
overflow-checks = true
codegen-units = 1
panic = "unwind"
"#,
        game_android = ws_canon.join("game/android").display().to_string(),
        surface_ffi = ws_canon
            .join("game/android/surface-ffi")
            .display()
            .to_string(),
        game_host = ws_canon.join("game/host").display().to_string(),
        gpu_vulkan = ws_canon.join("gpu/vulkan").display().to_string(),
        pkg = spec.package,
        pkg_dir = package_dir.display().to_string(),
    );

    let hosted_with_assets_expr = if baker == Baker::Assets || capabilities {
        format!("Some({crate_ident}::hosted_world_with_assets)")
    } else {
        "None".to_string()
    };

    let lib_rs = format!(
        r#"//! Generated per-app Android world table for `{pkg}` (LLP 1225.001 D2, LLP 1226.001 D3).
#![deny(unsafe_code)]
#![cfg(target_os = "android")]

use exact_game_android::{{Library, Owner, Registered}};
use exact_game_android_surface_ffi::{{
    android_window, api_level, jni_on_load, open_aaudio_stream, RawJavaVm,
}};
use exact_game_host::{{AudioPull, MobileAudioStream, Refusal}};
use exact_gpu_vulkan::AndroidWindow;
use std::ffi::c_void;
use std::sync::Arc;

#[cfg(exact_baked_shaders)]
const BUNDLE_SHA256: Option<&'static str> = Some(env!("EXACT_VULKAN_BUNDLE_SHA256"));
#[cfg(not(exact_baked_shaders))]
const BUNDLE_SHA256: Option<&'static str> = option_env!("EXACT_VULKAN_BUNDLE_SHA256");

pub struct AppWorld;

impl Library for AppWorld {{
    const GAMES: &'static [Registered] = &[Registered {{
        name: {stem_lit},
        hosted: {crate_ident}::hosted_world,
        bundle_sha256: BUNDLE_SHA256,
        hosted_with_assets: {hosted_with_assets_expr},
    }}];

    fn window(owner: &Owner) -> AndroidWindow {{
        android_window(owner)
    }}

    fn api_level() -> u32 {{
        api_level()
    }}

    fn open_audio(
        pull: Arc<dyn AudioPull>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Option<Box<dyn MobileAudioStream>>, Refusal> {{
        open_aaudio_stream(pull, wake).map(Some)
    }}
}}

/// Registers the shell's native methods for this app's sole world.
///
/// # Safety
/// The platform loader calls `JNI_OnLoad` once with its live `JavaVM`.
#[unsafe(no_mangle)]
#[allow(unsafe_code)]
pub unsafe extern "system" fn JNI_OnLoad(vm: *mut RawJavaVm, _: *mut c_void) -> i32 {{
    // SAFETY: the loader passes its live virtual machine on the loading thread.
    unsafe {{ jni_on_load::<AppWorld>(vm) }}
}}
"#,
        pkg = spec.package,
    );

    let manifest = out_dir.join("Cargo.toml");
    fs::write(&manifest, cargo_toml).map_err(|e| format!("write {}: {e}", manifest.display()))?;
    fs::write(src_dir.join("lib.rs"), lib_rs)
        .map_err(|e| format!("write {}: {e}", src_dir.join("lib.rs").display()))?;

    // Copy lockfile from app directory if present, otherwise from `game/Cargo.lock`
    // so offline builds resolve dependencies reproducibly.
    let app_lock = app_dir.join("Cargo.lock");
    let game_lock = ws_canon.join("game/Cargo.lock");
    let lock_src = if app_lock.is_file() {
        Some(app_lock)
    } else if game_lock.is_file() {
        Some(game_lock)
    } else {
        None
    };
    if let Some(src) = lock_src {
        fs::copy(&src, out_dir.join("Cargo.lock"))
            .map_err(|e| format!("copy {} -> Cargo.lock: {e}", src.display()))?;
    }

    Ok(Some(GeneratedWorldTable {
        spec,
        package_dir,
        baker,
        manifest,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap()
    }

    #[test]
    fn world_stem_strips_exact_game_prefix_and_validates_names() {
        assert_eq!(world_stem("exact-game-plant-life").unwrap(), "plant-life");
        assert_eq!(world_stem("exact-game-drift").unwrap(), "drift");
        assert_eq!(world_stem("exact-game-greybox").unwrap(), "greybox");
        assert_eq!(world_stem("exact-game-custom").unwrap(), "custom");
        assert_eq!(world_stem("chronobounce").unwrap(), "chronobounce");
        assert!(world_stem("").is_err());
        assert!(world_stem("9bad").is_err());
        assert!(world_stem("../escape").is_err());
    }

    #[test]
    fn seeded_unsupported_or_malformed_worlds_declarations_fail_closed() {
        // UI-only cases return Ok(None).
        assert_eq!(parse_worlds_value(&serde_json::json!({})).unwrap(), None);
        assert_eq!(
            parse_worlds_value(&serde_json::json!({ "worlds": null })).unwrap(),
            None
        );
        assert_eq!(
            parse_worlds_value(&serde_json::json!({ "worlds": {} })).unwrap(),
            None
        );

        // Valid single "world" succeeds.
        assert_eq!(
            parse_worlds_value(&serde_json::json!({
                "worlds": { "world": "exact-game-plant-life" }
            }))
            .unwrap(),
            Some(WorldSpec {
                package: "exact-game-plant-life".into(),
                stem: "plant-life".into(),
            })
        );

        // Seeded W1 failures: non-"world" key, two keys, non-object, non-string, empty string.
        for bad in [
            serde_json::json!({ "worlds": { "garden": "exact-game-plant-life" } }),
            serde_json::json!({ "worlds": { "world": "exact-game-plant-life", "extra": "exact-game-drift" } }),
            serde_json::json!({ "worlds": ["exact-game-plant-life"] }),
            serde_json::json!({ "worlds": { "world": 42 } }),
            serde_json::json!({ "worlds": { "world": "" } }),
        ] {
            assert!(
                parse_worlds_value(&bad).is_err(),
                "expected fail-closed refusal for {bad}"
            );
        }
    }

    #[test]
    fn generated_plant_life_world_table_links_only_plant_life_without_drift_greybox_or_apple_world()
    {
        let ws = root();
        let tmp = tempfile::tempdir().unwrap();
        let gen = generate_world_table(&ws, &ws.join("apps/plant-life"), tmp.path())
            .unwrap()
            .expect("plant-life declares a world");
        assert_eq!(gen.spec.package, "exact-game-plant-life");
        assert_eq!(gen.spec.stem, "plant-life");

        let cargo_toml = fs::read_to_string(&gen.manifest).unwrap();
        let lib_rs = fs::read_to_string(tmp.path().join("src/lib.rs")).unwrap();
        assert!(
            cargo_toml.contains("exact-game-plant-life ="),
            "{cargo_toml}"
        );
        assert!(
            cargo_toml.contains("features = [\"frame-pacing\"]"),
            "{cargo_toml}"
        );
        assert!(!cargo_toml.contains("exact-game-drift"), "{cargo_toml}");
        assert!(!cargo_toml.contains("exact-game-greybox"), "{cargo_toml}");
        assert!(!cargo_toml.contains("exact-apple-world"), "{cargo_toml}");
        assert!(
            lib_rs.contains("exact_game_plant_life::hosted_world"),
            "{lib_rs}"
        );
        assert!(lib_rs.contains("EXACT_VULKAN_BUNDLE_SHA256"), "{lib_rs}");
        assert!(lib_rs.contains("open_aaudio_stream"), "{lib_rs}");
        assert!(lib_rs.contains("fn open_audio("), "{lib_rs}");
        assert!(!lib_rs.contains("exact_game_drift"), "{lib_rs}");
        assert!(!lib_rs.contains("exact_game_greybox"), "{lib_rs}");

        // Hello app generates None (0 B world cost).
        let hello_tmp = tempfile::tempdir().unwrap();
        assert!(
            generate_world_table(&ws, &ws.join("apps/hello"), hello_tmp.path())
                .unwrap()
                .is_none()
        );
    }
}
