//! Build an app-specific Linux presenter from the installed SDK (LLP 1231.000 D29).
use exact_linux_api as api;
use exact_module_schema::{codegen, local, Target};
use exact_plan::Plan;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    process::Command,
};

#[derive(Default)]
struct Sources {
    camera: bool,
    clipboard: bool,
    files: BTreeMap<String, Vec<u8>>,
    packages: Vec<String>,
}

impl Sources {
    fn collect(root: &Path, plan: &Plan) -> Result<Self, String> {
        let mut out = Self {
            clipboard: exact_core_link::app_clipboard_writer(plan, &root.join("app.json"))?,
            ..Self::default()
        };
        let release = local::inspect(root, plan, Target::Linux)?;
        if !release.protocol_routes.is_empty() {
            return Err("Linux modules do not support protocol callbacks".into());
        }
        for (index, id) in release.implementations.keys().enumerate() {
            let schema = local::load(root, id, Target::Linux)?;
            out.camera |= local::linux_access(&schema)? == local::LinuxAccess::Camera;
            let api = codegen::generate_linux(&schema)?;
            syn::parse_file(&api)
                .map_err(|e| format!("{id} cannot generate Linux bindings: {e}"))?;
            let dir = root.join("modules").join(local::slug(id)?).join("linux");
            let source = fs::read(dir.join("lib.rs")).map_err(|e| format!("{id}: {e}"))?;
            let name = format!("provider{index}");
            for (file, bytes) in [
                ("implementation.rs", source),
                (
                    "schema.json",
                    serde_json::to_vec(&schema).map_err(|e| e.to_string())?,
                ),
                ("api.rs", api.into_bytes()),
                ("mod.rs", PACKAGE.as_bytes().to_vec()),
            ] {
                out.files.insert(format!("src/{name}/{file}"), bytes);
            }
            out.packages.push(name);
        }
        if out.packages.is_empty() && !out.clipboard {
            return Err("no Linux packages selected".into());
        }
        out.files.insert(
            "src/release.json".into(),
            serde_json::to_vec(&release).map_err(|e| e.to_string())?,
        );
        Ok(out)
    }

    fn verified(root: &Path, plan: &Plan, app: &api::App) -> Result<(Self, [u8; 32]), String> {
        let sources = Self::collect(root, plan)?;
        let input = sources.identity();
        if !matches!(&app.payload, Some(api::Payload::Providers(id)) if *id == input) {
            return Err("Linux provider inputs changed during the build".into());
        }
        Ok((sources, input))
    }

    fn identity(&self) -> [u8; 32] {
        let mut digest = Sha256::new();
        digest.update(api::Provider::Providers.protocol());
        for (path, data) in &self.files {
            digest.update(Sha256::digest(path.as_bytes()));
            digest.update(Sha256::digest(data));
        }
        digest.finalize().into()
    }

    fn main(&mut self, data: &[u8]) {
        let mut main = String::new();
        let mut packages = String::new();
        let mut views = String::new();
        for name in &self.packages {
            main.push_str(&format!("mod {name};\n"));
            views.push_str(&format!("{name}::api::UI,"));
            packages.push_str(&format!("{name}::package()?,\n"));
        }
        let digest: [u8; 32] = Sha256::digest(data).into();
        main.push_str(&format!(
            r#"fn main() -> Result<(), String> {{
    exact_linux::desktop::run_providers(
        {digest:?},
        include_bytes!("release.json"),
        vec![{packages}],
        &[{views}],
    )
}}
"#
        ));
        self.files.insert("src/main.rs".into(), main.into_bytes());
    }

    fn verify_inputs(&self, file: &Path) -> Result<(), String> {
        let deps =
            fs::read_to_string(file).map_err(|e| format!("read Linux compiler inputs: {e}"))?;
        let paths = deps
            .lines()
            .next()
            .and_then(|line| line.split_once(": "))
            .ok_or("missing Linux compiler inputs")?
            .1;
        let actual: BTreeSet<_> = paths.split_whitespace().collect();
        let expected: BTreeSet<_> = self.files.keys().map(String::as_str).collect();
        if let Some(path) = actual.difference(&expected).next() {
            return Err(format!(
                "Unexpected input {path:?}. A Linux provider must be self-contained in lib.rs"
            ));
        }
        if let Some(path) = expected.difference(&actual).next() {
            return Err(format!(
                "The Linux compiler omitted the staged input {path:?}"
            ));
        }
        Ok(())
    }
}

const PACKAGE: &str = r#"
pub mod api;
mod implementation;
use exact_linux::providers::Package;
pub fn package()->Result<Package,String>{
    Package::linked(include_bytes!("schema.json"),||Box::new(api::Provider::default()))
}
"#;

pub(super) fn describe(root: &Path, plan: &Plan, dev: bool) -> Result<api::App, String> {
    if root.join("app.ts").exists() || root.join("app.ibc").exists() {
        return Err("Linux module packages cannot yet be combined with an app worker".into());
    }
    api::providers::describe(root, plan, dev, Sources::collect(root, plan)?.identity())
}

const MANIFEST: &str = r#"
[workspace]
resolver = "2"

[package]
name = "exact-linux-provider"
version = "0.1.0"
edition = "2021"
publish = false

[dependencies]
exact-linux = { path = HOSTPATH, features = ["providers", "TRANSPORT"] }

[profile.dev]
debug = 0
panic = "unwind"
incremental = false

[profile.release]
opt-level = 2
panic = "unwind"
strip = true
"#;

pub(super) fn sdk_identity(root: &Path) -> std::io::Result<[u8; 32]> {
    // Cargo checks the vendored sources against Provider.lock. The SDK owns
    // the remaining sources, including the shared engine and kernel tables.
    let mut entries = fs::read_dir(root)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    let mut digest = Sha256::new();
    for entry in entries {
        let name = entry.file_name();
        let kind = entry.file_type()?;
        let path = entry.path();
        digest.update(Sha256::digest(name.as_encoded_bytes()));
        if kind.is_dir() {
            digest.update([0]);
            digest.update(sdk_identity(&path)?);
        } else if kind.is_file() {
            digest.update([1]);
            digest.update(Sha256::digest(fs::read(path)?));
        } else {
            return Err(std::io::Error::other(format!(
                "unexpected SDK entry {}",
                path.display()
            )));
        }
    }
    Ok(digest.finalize().into())
}

fn build_dir(root: &Path, sdk: [u8; 32]) -> std::path::PathBuf {
    root.join("target/exact-linux/modules")
        .join(exact_delivery::encode_hex(sdk))
}

#[test]
fn seeded_sdk_replacement_cannot_reuse_the_previous_presenter_build() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let sdk = root.join("linux-sdk");
    fs::create_dir(&sdk).unwrap();
    let source = sdk.join("lib.rs");
    let write = |bytes: &[u8]| {
        fs::write(&source, bytes).unwrap();
        fs::File::options()
            .write(true)
            .open(&source)
            .unwrap()
            .set_modified(std::time::SystemTime::UNIX_EPOCH)
            .unwrap();
        build_dir(root, sdk_identity(&sdk).unwrap())
    };
    let first = write(b"pub const REVISION: u8 = 1;");
    assert_ne!(write(b"pub const REVISION: u8 = 2;"), first);
    assert_eq!(write(b"pub const REVISION: u8 = 1;"), first);
}

pub(super) fn camera(root: &Path, plan: &Plan, app: &api::App) -> Result<bool, String> {
    let (sources, _) = Sources::verified(root, plan, app)?;
    Ok(sources.camera)
}

pub(super) fn link(
    root: &Path,
    app: &api::App,
    plan: &Plan,
    release: bool,
    output: &Path,
) -> Result<(), String> {
    let (mut sources, input) = Sources::verified(root, plan, app)?;
    let sdk = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("linux-sdk");
    let io = |e: std::io::Error| format!("Linux module SDK {}: {e}", sdk.display());
    let host = sdk.join("host/linux");
    use api::providers::Transport;
    let (extra, lock) = match api::providers::transport(app, plan) {
        Transport::Offline => ("desktop", "Provider.lock"),
        Transport::Reads => ("reads", "reads.lock"),
        Transport::Sends => ("sends", "sends.lock"),
    };
    let mut features = extra.to_owned();
    let mut lock = lock.to_owned();
    for (name, needed) in [("camera", sources.camera), ("clipboard", sources.clipboard)] {
        if needed {
            features.push_str(&format!(r#"", "{name}"#));
            lock = format!("{name}-{lock}");
        }
    }
    let manifest = MANIFEST.replace("TRANSPORT", &features).replace(
        "HOSTPATH",
        &toml::Value::String(host.to_str().ok_or("Linux SDK path needs UTF-8")?.into()).to_string(),
    );
    let lock = fs::read(sdk.join(&lock)).map_err(|e| format!("Linux SDK {lock}: {e}"))?;
    let toolchain = fs::read(sdk.join("rust-toolchain.toml")).map_err(io)?;
    let version = sdk_identity(&sdk).map_err(io)?;
    if toolchain != include_bytes!("../../../../rust-toolchain.toml") {
        return Err("Linux SDK requires a different Rust toolchain".into());
    }
    let mut hash = Sha256::new();
    for part in [
        &input[..],
        &lock,
        &toolchain,
        &version,
        features.as_bytes(),
        MANIFEST.as_bytes(),
        &[release as u8, !plan.views.is_empty() as u8],
    ] {
        hash.update(Sha256::digest(part));
    }
    let mut bound = app.clone();
    bound.payload = Some(api::Payload::Providers(hash.finalize().into()));
    let data = api::encode(&bound, plan)?;
    sources.main(&data);
    let tmp = tempfile::tempdir().map_err(io)?;
    let cwd = tmp.path();
    for (file, content) in &sources.files {
        let path = cwd.join(file);
        fs::create_dir_all(path.parent().unwrap()).map_err(io)?;
        fs::write(path, content).map_err(io)?;
    }
    fs::write(cwd.join("Cargo.toml"), manifest).map_err(io)?;
    fs::write(cwd.join("Cargo.lock"), lock).map_err(io)?;
    fs::write(cwd.join("rust-toolchain.toml"), toolchain).map_err(io)?;
    let target = build_dir(root, version);
    fs::create_dir_all(&target).map_err(io)?;
    let target = target.canonicalize().map_err(io)?;
    let build = fs::File::create(target.join("build.lock")).map_err(io)?;
    build.lock().map_err(io)?;
    let mut cargo = Command::new("cargo");
    cargo
        .current_dir(cwd)
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTC_WRAPPER")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env_remove("CARGO_BUILD_TARGET")
        .env_remove("RUSTUP_TOOLCHAIN");
    if !plan.views.is_empty() {
        cargo.env("RUSTFLAGS", "--cfg exact_native");
    }
    let vendor = sdk.with_file_name("linux-vendor");
    if vendor.is_dir() {
        let path = toml::Value::String(vendor.to_str().ok_or("Linux SDK path needs UTF-8")?.into());
        cargo
            .arg("--config")
            .arg(r#"source.crates-io.replace-with="vendored""#)
            .arg("--config")
            .arg(format!("source.vendored.directory={path}"));
    }
    cargo
        .args(["rustc", "--frozen", "--target-dir"])
        .arg(&target);
    if release {
        cargo.arg("--release");
    }
    let result = cargo
        .args(["--", "--emit=dep-info=inputs.d"])
        .output()
        .map_err(io)?;
    if !result.status.success() {
        return Err(format!(
            "Linux module compilation failed: {}",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    sources.verify_inputs(&cwd.join("inputs.d"))?;
    let exe = target
        .join(if release { "release" } else { "debug" })
        .join("exact-linux-provider");
    fs::copy(exe, output.join("app")).map_err(io)?;
    fs::write(output.join("app.exact"), data).map_err(io)
}
