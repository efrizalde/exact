//! The carrier built from an app's data crate: a generated `main` over [`crate::serve`],
//! compiled against this tree, and kept by the digest of its inputs, so that a second
//! session of an unchanged app starts it without building.
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

/// What every refusal here says to do.
const FIX: &str = "an app's sources are answered by its data crate: a Cargo package at `data/` whose library has one `impl DataSource for <unit struct>`";

/// The carrier of the app at `app`, built from `<app>/data` if no build of these inputs is
/// kept under `<app>/.exact/carrier`. Building is long work: a first build compiles the
/// runner the crate is written against.
pub fn built(app: &Path) -> Result<PathBuf, String> {
    build(drawing_module(app)?, false, &app.join(".exact/carrier"))
}

/// Build the worker selected by a plan that declares Canvas 2D surfaces.
pub fn built_drawing(app: &Path) -> Result<PathBuf, String> {
    build(drawing_module(app)?, true, &app.join(".exact/drawing"))
}

/// Build a Canvas worker from the app's data, keeping its outputs under a private target.
pub fn built_drawing_in(app: &Path, target: &Path) -> Result<PathBuf, String> {
    let module = drawing_module(app)?;
    let root = private_drawing_cache(app, &module.0, target)?;
    build(module, true, &root)
}

fn private_drawing_cache(app: &Path, data: &Path, target: &Path) -> Result<PathBuf, String> {
    let app = app.canonicalize().map_err(|e| e.to_string())?;
    let key = Sha256::new()
        .chain_update(app.as_os_str().as_encoded_bytes())
        .chain_update([0])
        .chain_update(data.as_os_str().as_encoded_bytes())
        .finalize();
    Ok(target
        .join("canvas-workers")
        .join(format!("{key:x}"))
        .join(".exact/drawing"))
}

fn build(
    (data, package, source): (PathBuf, String, String),
    drawing: bool,
    root: &Path,
) -> Result<PathBuf, String> {
    let tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    compile((data, package, source), drawing, root, &tree, false)
}

/// Build the unit constructor selected by the app's declaration against
/// a relocatable SDK. The SDK and application are trusted build inputs.
pub fn built_queries(
    data: &Path,
    package: &str,
    unit: &str,
    sdk: &Path,
    root: &Path,
) -> Result<PathBuf, String> {
    if !unit.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !unit.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err("expected a data constructor identifier".into());
    }
    compile(
        (data.to_owned(), package.into(), unit.into()),
        false,
        root,
        sdk,
        true,
    )
}

fn compile(
    (data, package, source): (PathBuf, String, String),
    drawing: bool,
    root: &Path,
    tree: &Path,
    installed: bool,
) -> Result<PathBuf, String> {
    let toolchain = std::env::current_exe().and_then(std::fs::metadata);
    let toolchain = toolchain.map_err(|e| format!("the session's own executable: {e}"))?;
    let tree = tree
        .canonicalize()
        .map_err(|e| format!("Rust SDK {}: {e}", tree.display()))?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let vars = std::env::vars_os();
    #[cfg(windows)]
    let vars = vars.map(|(name, value)| (name.to_ascii_uppercase(), value));
    let env: BTreeMap<OsString, OsString> = vars.collect();
    let digest = carrier_digest(
        &data,
        &package,
        &source,
        drawing,
        &tree,
        &cwd,
        &env,
        Some((toolchain.len(), toolchain.modified().ok())),
    )?;
    let digest = if installed {
        let version = isolated("rustc", &tree, root)?
            .arg("-vV")
            .output()
            .map_err(|e| e.to_string())?;
        if !version.status.success() {
            return Err(String::from_utf8_lossy(&version.stderr).into_owned());
        }
        let mut hash = Sha256::new();
        hash.update(b"queries-v1");
        hash.update(digest);
        hash.update(version.stdout);
        hash.update(
            std::fs::read(tree.join("kernel/tables/schema.json")).map_err(|e| e.to_string())?,
        );
        format!("{:x}", hash.finalize())
    } else {
        digest
    };
    let dir = root.join(&digest);
    build_cached(root, &dir, |dir, target| {
        let write = |name: &str, text: &str| {
            std::fs::write(dir.join(name), text)
                .map_err(|e| format!("{}: {e}", dir.join(name).display()))
        };
        let root_manifest =
            std::fs::read_to_string(tree.join("Cargo.toml")).map_err(|e| e.to_string())?;
        write(
            "Cargo.toml",
            &carrier_manifest(&data, &package, &tree, &root_manifest)?,
        )?;
        let serve = if drawing { "serve_drawing" } else { "serve" };
        write(
            "main.rs",
            &format!("fn main() {{\n    exact_engine_carrier::{serve}(app_data::{source});\n}}\n"),
        )?;
        for kept in ["Cargo.lock", "rust-toolchain.toml"] {
            write(
                kept,
                &std::fs::read_to_string(tree.join(kept)).map_err(|e| e.to_string())?,
            )?;
        }
        let mut cargo = if installed {
            isolated("cargo", &tree, root)?
        } else {
            Command::new("cargo")
        };
        cargo.args([
            "build",
            "--offline",
            "--quiet",
            "--message-format=json-render-diagnostics",
        ]);
        if installed {
            cargo.env("CARGO_PROFILE_DEV_DEBUG", "0");
            let vendor = tree.join("vendor");
            if vendor.is_dir() {
                cargo
                    .args([
                        "--config",
                        "source.crates-io.replace-with='sdk'",
                        "--config",
                    ])
                    .arg(format!("source.sdk.directory={}", toml_path(&vendor)?));
            }
        }
        if drawing {
            cargo.args(["--config", "build.rustflags=['--cfg','exact_canvas_draw']"]);
        }
        let output = cargo
            .arg("--manifest-path")
            .arg(dir.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(target)
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("RUSTUP_TOOLCHAIN")
            .output()
            .map_err(|e| format!("cargo did not run: {e}"))?;
        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            let tail: Vec<&str> = said.lines().rev().take(20).collect();
            let tail: Vec<&str> = tail.into_iter().rev().collect();
            return Err(format!(
                "the data crate did not build:\n{}",
                tail.join("\n")
            ));
        }
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|artifact| {
                artifact["reason"] == "compiler-artifact"
                    && artifact["target"]["name"] == "exact-carrier"
            })
            .find_map(|artifact| artifact["executable"].as_str().map(PathBuf::from))
            .ok_or_else(|| "Cargo did not report the exact-carrier executable".into())
    })
}

// Keep the application directory and its Cargo configuration out of
// SDK builds. The checkout builder keeps its original environment.
fn isolated(program: &str, tree: &Path, root: &Path) -> Result<Command, String> {
    let mut cmd = Command::new(program);
    let file =
        std::fs::read_to_string(tree.join("rust-toolchain.toml")).map_err(|e| e.to_string())?;
    let spec = file.parse::<toml::Table>().map_err(|e| e.to_string())?;
    let channel = spec
        .get("toolchain")
        .and_then(|t| t.get("channel"))
        .and_then(|t| t.as_str())
        .ok_or("missing SDK toolchain")?;
    cmd.current_dir(tree.ancestors().last().unwrap())
        .env_clear()
        .arg(format!("+{channel}"));
    for key in ["PATH", "HOME", "RUSTUP_HOME", "LD_LIBRARY_PATH", "TMPDIR"] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    if tree.join("vendor").is_dir() {
        cmd.env("CARGO_HOME", root.join("cargo-home"));
    }
    Ok(cmd)
}

fn carrier_manifest(
    data: &Path,
    package: &str,
    tree: &Path,
    manifest: &str,
) -> Result<String, String> {
    let data_path = toml_path(data)?;
    let carrier_path = toml_path(&tree.join("engine/carrier"))?;
    let package = toml::Value::String(package.to_owned());
    Ok(format!(
        "[package]\nname = \"exact-carrier\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n\
                 [[bin]]\nname = \"exact-carrier\"\npath = \"main.rs\"\n\n\
                 [dependencies]\napp-data = {{ path = {data_path}, package = {package} }}\n\
                 exact-engine-carrier = {{ path = {carrier_path} }}\n\n[workspace]\n\n{}",
        patches(manifest, tree)?
    ))
}

fn toml_path(path: &Path) -> Result<toml::Value, String> {
    toml::Value::try_from(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn build_cached(
    root: &Path,
    dir: &Path,
    compile: impl FnOnce(&Path, &Path) -> Result<PathBuf, String>,
) -> Result<PathBuf, String> {
    let exe = dir.join(format!("carrier{}", std::env::consts::EXE_SUFFIX));
    if exe.is_file() {
        return Ok(exe);
    }
    std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let lock_path = root.join("build.lock");
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    // Keep ownership after Cargo releases its target lock and until the executable is copied.
    lock.lock()
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    if exe.is_file() {
        return Ok(exe);
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let target = root.join("target");
    let product = compile(dir, &target)?;
    // Copy to a unique staging path and rename into place so a later build never
    // rewrites a running carrier and concurrent attempts never share a staging file.
    stage_copy(&product, dir, &exe)?;
    Ok(exe)
}

fn stage_copy(from: &Path, dir: &Path, exe: &Path) -> Result<(), String> {
    let mut attempt = 0u32;
    let fresh = loop {
        let candidate = dir.join(format!("carrier.{}.{attempt}.new", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => break candidate,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => attempt += 1,
            Err(e) => return Err(format!("{}: {e}", candidate.display())),
        }
    };
    let result = std::fs::copy(from, &fresh)
        .and_then(|_| std::fs::rename(&fresh, exe))
        .map_err(|e| e.to_string());
    if result.is_err() {
        let _ = std::fs::remove_file(&fresh);
    }
    result
}

/// Locate the unit data source that the generated carrier owns.
pub fn drawing_module(app: &Path) -> Result<(PathBuf, String, String), String> {
    let data = app.join("data");
    let data = data
        .canonicalize()
        .map_err(|e| format!("{}: {e}; {FIX}", data.join("Cargo.toml").display()))?;
    let manifest = std::fs::read_to_string(data.join("Cargo.toml"))
        .map_err(|e| format!("{}: {e}; {FIX}", data.join("Cargo.toml").display()))?;
    let package = package(&manifest).ok_or(format!("data/Cargo.toml names no package; {FIX}"))?;
    let lib = std::fs::read_to_string(data.join("src/lib.rs")).unwrap_or_default();
    let source = source(&lib)?;
    Ok((data, package, source))
}

/// The package a manifest names.
fn package(manifest: &str) -> Option<String> {
    manifest
        .parse::<toml::Table>()
        .ok()?
        .get("package")?
        .get("name")?
        .as_str()
        .map(str::to_owned)
}

/// The one unit struct the crate's library implements `DataSource` for.
fn source(lib: &str) -> Result<String, String> {
    let named: Vec<&str> = lib
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix("impl DataSource for "))
        .filter_map(|rest| rest.split([' ', '{']).next())
        .collect();
    match named.as_slice() {
        [one] => Ok(one.to_string()),
        _ => Err(format!(
            "data/src/lib.rs implements DataSource {} times, not once; {FIX}",
            named.len()
        )),
    }
}

/// The tree's `[patch.crates-io]` section, if any, with its paths made absolute,
/// so that the carrier compiles the crates the session did.
pub fn patches(manifest: &str, tree: &Path) -> Result<String, String> {
    let mut root = manifest.parse::<toml::Table>().map_err(|e| e.to_string())?;
    let Some(mut registry) = root
        .get_mut("patch")
        .and_then(toml::Value::as_table_mut)
        .and_then(|patch| patch.remove("crates-io"))
    else {
        return Ok(String::new());
    };
    let entries = registry
        .as_table_mut()
        .ok_or("Cargo requires a table for crates.io patches")?;
    for (_, patch) in entries.iter_mut() {
        if let Some(path) = patch.get_mut("path") {
            *path =
                toml_path(&tree.join(path.as_str().ok_or("Cargo patch paths must be strings")?))?;
        }
    }
    let patches = BTreeMap::from([("patch", BTreeMap::from([("crates-io", registry)]))]);
    toml::to_string(&patches).map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
fn carrier_digest(
    data: &Path,
    package: &str,
    source: &str,
    drawing: bool,
    tree: &Path,
    cwd: &Path,
    env: &BTreeMap<OsString, OsString>,
    toolchain: Option<(u64, Option<std::time::SystemTime>)>,
) -> Result<String, String> {
    let mut hash = CacheKey::default();
    hash.frame(b"exact-carrier-v2");
    hash.frame(&[u8::from(drawing)]);
    hash.frame(package.as_bytes());
    hash.frame(source.as_bytes());
    if let Some((len, modified)) = toolchain {
        hash.frame(&len.to_le_bytes());
        hash.frame(format!("{modified:?}").as_bytes());
    }
    let mut roots = vec![data.to_path_buf(), tree.join("engine/carrier")];
    for kept in ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"] {
        let path = tree.join(kept);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        hash.frame(b"workspace-file");
        hash.frame(kept.as_bytes());
        hash.frame(&bytes);
        if kept == "Cargo.toml" {
            let manifest =
                String::from_utf8(bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            let patch = patches(&manifest, tree)?;
            roots.extend(manifest_path_deps(&patch)?);
        }
    }
    hash_crate_graph(&mut hash, &roots)?;
    hash.frame(b"carrier-env");
    for (name, value) in env {
        if carrier_build_environment(name) {
            hash.frame(name.as_encoded_bytes());
            hash.frame(value.as_encoded_bytes());
        }
    }
    hash_cargo_configs(&mut hash, cwd, data, env)?;
    Ok(hash.finish())
}

fn carrier_build_environment(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    matches!(
        name,
        "ICU4X_DATA_DIR"
            | "LIBC_BUILD_VERBOSE"
            | "RUSTC_BOOTSTRAP"
            | "RUST_LIBC_UNSTABLE_FREEBSD_VERSION"
            | "RUSTC"
            | "CC"
            | "AR"
            | "CXX"
            | "CARGO_INCREMENTAL"
    ) || ([
        "CARGO_PROFILE_",
        "CARGO_TARGET_",
        "CARGO_BUILD_",
        "CARGO_CFG_",
        "CARGO_FEATURE_",
        "CARGO_UNSTABLE_",
        "RUSTC_",
        "RUSTFLAGS",
        "RUSTDOCFLAGS",
        "SOURCE_DATE_EPOCH",
        "CARGO_ENCODED_RUSTFLAGS",
        "SDKROOT",
        "DEVELOPER_DIR",
        "MACOSX_DEPLOYMENT_TARGET",
        "IPHONEOS_DEPLOYMENT_TARGET",
        "CC_",
        "CFLAGS",
        "AR_",
        "CXX_",
        "CXXFLAGS",
        "LDFLAGS",
    ]
    .into_iter()
    .any(|prefix| name.starts_with(prefix))
        && !matches!(
            name,
            "CARGO_TARGET_DIR" | "CARGO_BUILD_JOBS" | "CARGO_BUILD_TARGET_DIR"
        ))
}

fn hash_cargo_configs(
    hash: &mut CacheKey,
    cwd: &Path,
    data: &Path,
    env: &BTreeMap<OsString, OsString>,
) -> Result<(), String> {
    hash.frame(b"cargo-configs");
    let cargo_home = env
        .get(OsStr::new("CARGO_HOME"))
        .filter(|path| !path.is_empty())
        .map(|path| cwd.join(path))
        .or_else(|| std::env::home_dir().map(|home| home.join(".cargo")));
    let mut seen = BTreeSet::new();
    let mut dirs = Vec::new();
    let mut push_dir = |tag: &'static str, dir: PathBuf| {
        if seen.insert(dir.clone()) {
            dirs.push((tag, dir));
        }
    };
    for ancestor in cwd.ancestors() {
        push_dir("cwd", ancestor.join(".cargo"));
    }
    for ancestor in data.ancestors() {
        push_dir("data", ancestor.join(".cargo"));
    }
    if let Some(home) = cargo_home {
        push_dir("home", home);
    }
    for (tag, directory) in dirs {
        for file in ["config", "config.toml"] {
            let path = directory.join(file);
            match std::fs::read(&path) {
                Ok(bytes) => {
                    hash.frame(tag.as_bytes());
                    hash.frame(path.as_os_str().as_encoded_bytes());
                    hash.frame(&bytes);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) => {}
                Err(error) => return Err(format!("{}: {error}", path.display())),
            }
        }
    }
    Ok(())
}

fn hash_crate_graph(hash: &mut CacheKey, roots: &[PathBuf]) -> Result<(), String> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    for root in roots {
        let canonical = root
            .canonicalize()
            .map_err(|e| format!("{}: {e}", root.display()))?;
        if visited.insert(canonical.clone()) {
            queue.push_back(canonical);
        }
    }
    while let Some(dir) = queue.pop_front() {
        let manifest_path = dir.join("Cargo.toml");
        let manifest = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
        for rel in manifest_path_deps(&manifest)
            .map_err(|e| format!("{}: {e}", manifest_path.display()))?
        {
            let dep = dir.join(&rel);
            let canonical = dep
                .canonicalize()
                .map_err(|e| format!("{}: {e}", dep.display()))?;
            if visited.insert(canonical.clone()) {
                queue.push_back(canonical);
            }
        }
    }
    for crate_root in visited {
        hash.frame(b"crate");
        hash.frame(crate_root.as_os_str().as_encoded_bytes());
        let mut ancestors = BTreeSet::from([crate_root.clone()]);
        hash_dir(&crate_root, &crate_root, hash, &mut ancestors)?;
    }
    Ok(())
}

fn hash_dir(
    dir: &Path,
    root: &Path,
    hash: &mut CacheKey,
    ancestors: &mut BTreeSet<PathBuf>,
) -> Result<(), String> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        entries.push(entry.map_err(|e| format!("{}: {e}", dir.display()))?);
    }
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == "target" || name_str.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let relative = path.strip_prefix(root).unwrap_or(&path);
        let file_type = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if file_type.is_dir() {
            hash.frame(b"dir");
            hash.frame(relative.as_os_str().as_encoded_bytes());
            hash_dir(&path, root, hash, ancestors)?;
        } else if file_type.is_file() {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            hash.frame(b"file");
            hash.frame(relative.as_os_str().as_encoded_bytes());
            hash.frame(&bytes);
        } else if file_type.is_symlink() {
            let meta = std::fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if meta.is_dir() {
                let canon = path
                    .canonicalize()
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                if ancestors.insert(canon.clone()) {
                    hash.frame(b"dir");
                    hash.frame(relative.as_os_str().as_encoded_bytes());
                    hash_dir(&path, root, hash, ancestors)?;
                    ancestors.remove(&canon);
                }
            } else if meta.is_file() {
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                hash.frame(b"file");
                hash.frame(relative.as_os_str().as_encoded_bytes());
                hash.frame(&bytes);
            }
        }
    }
    Ok(())
}

/// Local path dependencies declared in build-time dependency or patch sections of a Cargo manifest.
fn manifest_path_deps(manifest: &str) -> Result<Vec<PathBuf>, String> {
    let manifest = manifest.parse::<toml::Table>().map_err(|e| e.to_string())?;
    let mut paths = Vec::new();
    let mut add = |deps: &toml::Table| {
        paths.extend(
            deps.values()
                .filter_map(|dep| dep.get("path")?.as_str().map(PathBuf::from)),
        );
    };
    let targets = manifest
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(|targets| targets.values())
        .filter_map(toml::Value::as_table);
    for section in std::iter::once(&manifest).chain(targets) {
        for name in ["dependencies", "build-dependencies"] {
            if let Some(deps) = section.get(name).and_then(toml::Value::as_table) {
                add(deps);
            }
        }
    }
    if let Some(patches) = manifest.get("patch").and_then(toml::Value::as_table) {
        for registry in patches.values().filter_map(toml::Value::as_table) {
            add(registry);
        }
    }
    Ok(paths)
}

#[derive(Default)]
struct CacheKey(Sha256);

impl CacheKey {
    fn frame(&mut self, bytes: &[u8]) {
        self.0.update((bytes.len() as u64).to_le_bytes());
        self.0.update(bytes);
    }

    fn finish(self) -> String {
        format!("{:x}", self.0.finalize())
    }
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod build_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_is_the_one_implementation() {
        assert_eq!(
            source("pub struct A;\nimpl DataSource for A {\n}").unwrap(),
            "A"
        );
        let two = "impl DataSource for A {}\nimpl DataSource for B {}";
        assert!(source(two).unwrap_err().contains("2 times"));
        assert!(source("").unwrap_err().contains("0 times"));
    }

    #[test]
    fn the_package_is_named_in_its_section() {
        let manifest = "[package]\nname = \"caltrain-data\"\n\n[lib]\nname = \"caltrain_data\"\n";
        assert_eq!(package(manifest).as_deref(), Some("caltrain-data"));
    }

    #[test]
    fn patches_are_the_one_section_made_absolute() {
        let manifest =
            "[a]\n[patch.crates-io]\ncrate_a = { path = \"vendor/crate_a\" }\n\n[profile.release]\n";
        let made = patches(manifest, Path::new("/t")).unwrap();
        let table = made.parse::<toml::Table>().unwrap();
        assert_eq!(table.len(), 1);
        assert_eq!(
            table["patch"]["crates-io"]["crate_a"]["path"]
                .as_str()
                .map(Path::new),
            Some(Path::new("/t/vendor/crate_a"))
        );
        assert_eq!(patches("[a]\n", Path::new("/t")).unwrap(), "");
        assert!(patches("[patch.crates-io]\n[patch.crates-io]\n", Path::new("/t")).is_err());
    }

    #[cfg(unix)]
    fn write_script(path: &Path, tag: &str) -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(path, format!("#!/bin/sh\necho {tag}\n")).map_err(|e| e.to_string())?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())
    }

    #[cfg(unix)]
    #[test]
    fn concurrent_same_digest_builds_serialize_and_produce_valid_binary() {
        use std::sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Barrier,
        };
        let root =
            std::env::temp_dir().join(format!("exact-carrier-same-digest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("0000000000000001");
        let barrier = Barrier::new(4);
        let builds = AtomicUsize::new(0);
        let active = AtomicBool::new(false);
        let paths: Vec<PathBuf> = std::thread::scope(|scope| {
            (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        build_cached(&root, &dir, |dir, target| {
                            assert!(
                                !active.swap(true, Ordering::SeqCst),
                                "concurrent compile overlapped under build.lock"
                            );
                            builds.fetch_add(1, Ordering::SeqCst);
                            std::fs::write(dir.join("Cargo.toml"), "manifest").unwrap();
                            std::thread::sleep(std::time::Duration::from_millis(20));
                            let product = target.join("fixture-carrier");
                            write_script(&product, "same-digest")?;
                            active.store(false, Ordering::SeqCst);
                            Ok(product)
                        })
                        .unwrap()
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect()
        });
        assert_eq!(builds.load(Ordering::SeqCst), 1);
        let expected = dir.join("carrier");
        for path in paths {
            assert_eq!(path, expected);
            let out = Command::new(&path).output().unwrap();
            assert!(out.status.success());
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "same-digest");
        }
        assert!(
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .all(|entry| !entry.file_name().to_string_lossy().ends_with(".new")),
            "no leftover staging files"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn concurrent_different_digest_builds_do_not_clobber_shared_target() {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Barrier,
        };
        let root =
            std::env::temp_dir().join(format!("exact-carrier-diff-digest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let barrier = Barrier::new(4);
        let active = AtomicBool::new(false);
        let results: Vec<(String, PathBuf)> = std::thread::scope(|scope| {
            (0..4)
                .map(|i| {
                    let root = &root;
                    let barrier = &barrier;
                    let active = &active;
                    scope.spawn(move || {
                        let tag = format!("digest-{i}");
                        let dir = root.join(&tag);
                        barrier.wait();
                        let exe = build_cached(root, &dir, |_dir, target| {
                            assert!(
                                !active.swap(true, Ordering::SeqCst),
                                "concurrent compile overlapped under build.lock"
                            );
                            let product = target.join("fixture-carrier");
                            write_script(&product, &tag)?;
                            std::thread::sleep(std::time::Duration::from_millis(15));
                            active.store(false, Ordering::SeqCst);
                            Ok(product)
                        })
                        .unwrap();
                        (tag, exe)
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect()
        });
        for (tag, exe) in results {
            let out = Command::new(&exe).output().unwrap();
            assert!(out.status.success());
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), tag);
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
