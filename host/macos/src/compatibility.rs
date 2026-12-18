//! Evidence for the last successful Mac development build (LLP 1258.002 D2).
use super::{macos_target_triple, prebuilt, select, MacosAppConfig, PresentedApp};
use serde_json::{json, Value};
#[cfg(any(target_os = "macos", all(test, unix)))]
use sha2::Digest;
#[cfg(any(target_os = "macos", all(test, unix)))]
use std::time::{SystemTime, UNIX_EPOCH};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn requirements(
    app: &PresentedApp,
    config: &MacosAppConfig,
    dir: &Path,
    worlds: bool,
) -> (bool, Value) {
    let plan = &app.plan;
    let mut required = select::select_with_modules(
        plan,
        config,
        false,
        app.packages.local_views(),
        app.packages.calls,
    )
    .capabilities();
    for (selected, binding) in [
        (app.packages.selected(), "packages"),
        (!app.resources.is_empty(), "resources"),
        (app.origin_envelope.is_some(), "origin"),
        (worlds, "worlds"),
        (config.workspace.is_some(), "workspace_bindings"),
        (!config.url_schemes.is_empty(), "url_schemes"),
        (dir.join("delivery.json").is_file(), "delivery"),
        (
            dir.join("app.ts").is_file() || exact_core_plan::has_app_sources(plan),
            "app_sources",
        ),
        (crate::reader::selected(plan), "reader"),
    ] {
        if selected {
            required.insert(binding);
        }
    }
    let provided = select::dynamic_dev_selection(&config.minimum_os).capabilities();
    let missing: Vec<_> = required.difference(&provided).collect();
    (
        missing.is_empty(),
        json!({
            "required": required, "provided": provided, "missing": missing,
            "target": macos_target_triple(), "minimum_os": config.minimum_os,
            "plan_format": format!("{:016x}", exact_plan::FORMAT_DIGEST),
        }),
    )
}

pub(super) fn manifest(inputs: &str, report: &Value) -> Result<Value, String> {
    let builder = std::env::current_exe().map_err(|e| e.to_string())?;
    let version = |args: &[&str]| {
        super::sdk_tool("xcrun", &super::strings(args))
            .map_err(|e| format!("identify macOS toolchain: {e:?}"))
    };
    Ok(json!({
        "sdk": version(&["--sdk", "macosx", "--show-sdk-build-version"])?,
        "swift": version(&["--sdk", "macosx", "swiftc", "--version"])?,
        "clang": version(&["--sdk", "macosx", "clang", "--version"])?,
        "builder": prebuilt::digest(&builder)?,
        "inputs": inputs, "provided": report["provided"], "plan_format": report["plan_format"],
        "target": report["target"], "minimum_os": report["minimum_os"],
    }))
}

fn host_key(dir: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(dir.join(".host-key")).ok()?).ok()
}

pub(super) fn mismatch<'a>(dir: &Path, executable: &Path, manifest: &'a Value) -> Option<&'a str> {
    let Some(record) = host_key(dir) else {
        return Some("missing or unreadable template record");
    };
    for (key, value) in manifest.as_object().into_iter().flatten() {
        if record["manifest"][key] != *value {
            return Some(key);
        }
    }
    let Ok(digest) = prebuilt::digest(executable) else {
        return Some("missing template executable");
    };
    (record != json!({"manifest": manifest, "executable": digest})).then_some("template integrity")
}

pub(super) fn seal(dir: &Path, executable: &Path, manifest: &Value) -> Result<(), String> {
    let record = json!({"manifest": manifest, "executable": prebuilt::digest(executable)?});
    fs::write(dir.join(".host-key"), record.to_string()).map_err(|e| e.to_string())
}

pub(super) fn record(
    stage: &Path,
    mut report: Value,
    action: &str,
    plan: &str,
) -> Result<PathBuf, String> {
    report["action"] = json!(action);
    report["plan"] = json!(plan);
    let path = stage.join("host-decision.json");
    fs::write(&path, report.to_string()).map_err(|e| e.to_string())?;
    Ok(path)
}

// Local freshness only. The device, inode and change time also catch replacements
// and edits that preserve a file's length and modification time.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn stamp(hash: &mut super::Sha256, path: &Path) -> Option<i64> {
    use std::os::unix::fs::MetadataExt;
    let meta = path.metadata().ok()?;
    hash.update(path.as_os_str().as_encoded_bytes());
    hash.update(meta.dev().to_le_bytes());
    hash.update(meta.ino().to_le_bytes());
    hash.update(meta.len().to_le_bytes());
    hash.update(meta.ctime().to_le_bytes());
    hash.update(meta.ctime_nsec().to_le_bytes());
    hash.update(meta.mtime().to_le_bytes());
    hash.update(meta.mtime_nsec().to_le_bytes());
    Some(meta.ctime())
}

#[cfg(any(target_os = "macos", all(test, unix)))]
pub(super) fn rust_inputs(deps: &Path, root: &Path, started: SystemTime) -> Option<super::Sha256> {
    let mut hash = super::Sha256::new();
    // A source edited during Cargo validation must not get a fresh stamp.
    let cutoff = started.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let mut source = |path: &Path| (stamp(&mut hash, path)? < cutoff as i64).then_some(());
    let data = visit_inputs(deps, root, &mut source)?;
    hash.update(data.as_bytes());
    Some(hash)
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn visit_inputs(
    deps: &Path,
    root: &Path,
    mut source: impl FnMut(&Path) -> Option<()>,
) -> Option<String> {
    let data = fs::read_to_string(deps).ok()?;
    let (_, files) = data.trim_end().split_once(": ")?;
    if files.is_empty() || files.contains(['\\', '\n']) {
        return None;
    }

    let mut dirs = std::collections::BTreeSet::new();
    for file in files.split_whitespace().map(Path::new) {
        if !file.is_absolute() {
            return None;
        }
        source(file)?;
        for dir in file.parent()?.ancestors() {
            if !dir.starts_with(root) || !dirs.insert(dir) {
                break;
            }
        }
    }
    for dir in dirs {
        for name in ["Cargo.toml", "build.rs"] {
            let path = dir.join(name);
            if path.try_exists().ok()? {
                source(&path)?;
            }
        }
    }
    Some(data)
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn archive_path(work: &Path, manifest: &Value) -> Option<PathBuf> {
    let path = Path::new(manifest["archive_path"].as_str()?);
    path.components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
        .then(|| work.join(path))
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn restored_input(work: &Path, dir: &Path, root: &Path) -> Option<bool> {
    use std::os::unix::fs::MetadataExt;
    let archive = archive_path(work, &host_key(dir)?["manifest"])?;
    let meta = archive.metadata().ok()?;
    let built = (meta.mtime(), meta.mtime_nsec());
    // Cargo can return a fresh archive for a replacement with an old mtime.
    // Reset only the dynamic compiler cache, under its lock, before asking Cargo.
    let mut restored = false;
    visit_inputs(&archive.with_extension("d"), root, |file| {
        let input = file.metadata().ok()?;
        restored |= (input.ctime(), input.ctime_nsec()) > built
            && (input.mtime(), input.mtime_nsec()) <= built;
        Some(())
    });
    Some(restored)
}

#[cfg(any(target_os = "macos", all(test, unix)))]
pub(super) fn prepare_archive(work: &Path, dir: &Path, root: &Path) -> Result<(), String> {
    let cache = work.join("rust-core-dynamic");
    if cache.try_exists().map_err(|e| e.to_string())?
        && restored_input(work, dir, root).unwrap_or(true)
    {
        let old = tempfile::tempdir_in(work).map_err(|e| e.to_string())?;
        fs::rename(cache, old.path().join("stale"))
            .map_err(|e| format!("reset stale Mac development archive: {e}"))?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(super) fn snapshot(
    work: &Path,
    executable: &Path,
    current: &Path,
    inputs: &str,
    started: SystemTime,
) -> Option<(String, Value)> {
    use std::env;
    let root = super::root();
    let record = fs::read(current.join(".host-key")).ok()?;
    let host: Value = serde_json::from_slice(&record).ok()?;
    let manifest = host.get("manifest")?;
    if manifest["inputs"] != inputs {
        return None;
    }
    let archive = archive_path(work, manifest)?;
    let mut hash = rust_inputs(&archive.with_extension("d"), &root, started)?;
    hash.update(&record);
    for file in [executable, &archive, &env::current_exe().ok()?] {
        stamp(&mut hash, file)?;
    }
    for name in [
        "Cargo.lock",
        "rust-toolchain.toml",
        "toolchain/device/release.toml",
        "toolchain/device/remap-rustc",
    ] {
        stamp(&mut hash, &root.join(name))?;
    }
    let home = PathBuf::from(env::var_os("HOME")?);
    let location = |key, default: &str| {
        env::var_os(key)
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(default))
    };
    let configs = root.ancestors().map(|dir| dir.join(".cargo"));
    for dir in configs.chain([location("CARGO_HOME", ".cargo")]) {
        for name in ["config.toml", "config"] {
            let path = dir.join(name);
            if path.try_exists().ok()? {
                stamp(&mut hash, &path)?;
            }
        }
    }

    let dev = env::var_os("DEVELOPER_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/var/db/xcode_select_link".into());
    for name in [
        "Toolchains/XcodeDefault.xctoolchain/usr/bin/swiftc",
        "Toolchains/XcodeDefault.xctoolchain/usr/bin/swift-frontend",
        "Toolchains/XcodeDefault.xctoolchain/usr/bin/clang",
        "Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk/SDKSettings.json",
    ] {
        stamp(&mut hash, &dev.join(name))?;
    }
    for name in ["cargo", "rustc", "xcrun"] {
        let path = env::split_paths(&env::var_os("PATH")?)
            .map(|dir| dir.join(name))
            .find(|p| p.is_file())?;
        stamp(&mut hash, &path)?;
    }
    let rustup = location("RUSTUP_HOME", ".rustup");
    let pin = fs::read_to_string(root.join("rust-toolchain.toml")).ok()?;
    let channel = pin.split_once("channel = \"")?.1.split_once('"')?.0;
    let bin = rustup.join(format!(
        "toolchains/{channel}-{}/bin",
        macos_target_triple()
    ));
    for name in ["cargo", "rustc"] {
        stamp(&mut hash, &bin.join(name))?;
    }
    // Custom launchers may resolve tools outside the standard installations.
    for (k, v) in env::vars_os().collect::<std::collections::BTreeMap<_, _>>() {
        let name = k.to_str()?;
        if name.starts_with("RUSTC")
            || name.starts_with("CARGO_BUILD_RUSTC")
            || matches!(
                name,
                "EXACT_APPLE_TOOLS" | "RUSTUP_TOOLCHAIN" | "TOOLCHAINS" | "ICU4X_DATA_DIR"
            )
        {
            return None;
        }
        if exact_apple_tool::build::build_environment(&k)
            || name.starts_with("EXACT_")
            || name.ends_with("PATH")
            || matches!(name, "CARGO_HOME" | "RUSTUP_HOME" | "HOME")
        {
            hash.update(k.as_encoded_bytes());
            hash.update([0]);
            hash.update(v.as_encoded_bytes());
            hash.update([0]);
        }
    }
    Some((format!("{:x}", hash.finalize()), manifest.clone()))
}
