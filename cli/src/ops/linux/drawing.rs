//! Build the declared GTK drawing profile (LLP 1231.000 D30).
use super::*;

const HOST: &str = r#"[workspace]
members=["data","projector"]
resolver="2"

[package]
name="exact-linux-drawing"
edition="2021"
version="0.1.0"
publish=false

[[bin]]
name="queries"
path="queries.rs"

[[bin]]
name="presenter"
path="presenter.rs"

[dependencies]
app-data={path="data"}
projector={path="projector",optional=true}
exact-linux={path="sdk/host/linux",features=["FEATURE"]}
exact-engine-carrier={path="sdk/engine/carrier"}

[profile.dev]
debug=0
incremental=false

[profile.release]
opt-level=2
strip=true
"#;

const DATA: &str = r#"[package]
name="app-data"
edition="2021"
version="0.1.0"

[dependencies]
exact-data-seam={path="sdk/data/seam"}
"#;

const PROJECTOR: &str = r#"[package]
name="projector"
edition="2021"
version="0.1.0"

[dependencies]
exact-linux={path="sdk/host/linux",features=["vulkan-canvas"]}
exact-core-engine={path="sdk/engine/core-engine",features=["canvas-draw"]}
exact-data-seam={path="sdk/data/seam"}
exact-scene={path="sdk/scene"}
"#;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Setting {
    drawers: Vec<String>,
    projector: Option<String>,
    artwork: Option<String>,
    page: Option<Vec<String>>,
}

pub(super) fn setting(root: &Path) -> Result<Option<Setting>, String> {
    use serde::Deserialize;
    contract::Manifest::read(root)?
        .json
        .pointer("/host/linux/drawing")
        .map(|value| Setting::deserialize(value).map_err(|e| format!("host.linux.drawing: {e}")))
        .transpose()
}

impl Setting {
    pub(super) fn prepare(
        self,
        root: &Path,
        plan: &exact_plan::Plan,
        name: &str,
        release: Option<api::delivery::Release<'_>>,
    ) -> Result<api::App, String> {
        let selected = live::selection(root, name)?;
        if !selected.drawing {
            return Err(
                "Add a matching exact_logic_abi::export_draw! to the Linux query module.".into(),
            );
        }
        let bind = |name: String| {
            let surface = plan
                .surfaces
                .iter()
                .find(|s| plan.str(s.name) == name)
                .ok_or_else(|| format!("No Contract canvas uses {name}."))?;
            Ok::<_, String>((name, surface.args.len as usize))
        };
        let roles = api::activity::Drawing {
            drawers: self
                .drawers
                .into_iter()
                .map(bind)
                .collect::<Result<_, _>>()?,
            projector: self.projector.map(bind).transpose()?,
            artwork: self.artwork.map(bind).transpose()?,
        };
        let app = match self.page {
            Some(names) => roles.product_with_page(
                root,
                plan,
                name,
                release,
                &names.iter().map(String::as_str).collect::<Vec<_>>(),
            )?,
            None => roles.product(root, plan, name, release)?,
        };
        sources(root, roles.needs_projector_crate())?;
        Ok(app)
    }
}

type Sources = std::collections::BTreeMap<PathBuf, Vec<u8>>;

fn sources(root: &Path, projector: bool) -> Result<Sources, String> {
    fn collect(root: &Path, dir: &Path, files: &mut Sources) -> std::io::Result<()> {
        for entry in fs::read_dir(root.join(dir))? {
            let entry = entry?;
            let rel = dir.join(entry.file_name());
            let ty = entry.file_type()?;
            if ty.is_dir() {
                collect(root, &rel, files)?;
            } else if ty.is_file() && rel.extension().is_some_and(|e| e == "rs") {
                files.insert(rel, fs::read(entry.path())?);
            } else {
                return Err(std::io::Error::other(format!(
                    "Expected local Rust sources under {}",
                    dir.display()
                )));
            }
        }
        Ok(())
    }
    let root = root.canonicalize().map_err(io)?;
    let mut files = Sources::new();
    for part in ["data", "projector"] {
        if part == "projector" && !projector {
            continue;
        }
        let dir = Path::new(part).join("src");
        let path = root.join(&dir);
        if path.canonicalize().as_ref().ok() != Some(&path) || !path.join("lib.rs").is_file() {
            return Err(format!(
                "Provide a local {part}/src/lib.rs for the Linux drawing presenter."
            ));
        }
        if part == "projector"
            && (root.join("projector/build.rs").exists()
                || root.join("projector/Cargo.toml").exists())
        {
            return Err("The Linux SDK supplies the projector manifest. Keep only its Rust sources under projector/src.".into());
        }
        collect(&root, &dir, &mut files).map_err(|e| e.to_string())?;
    }
    Ok(files)
}

fn source_digest(inputs: &Sources, unit: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(Sha256::digest(unit.as_bytes()));
    for (path, bytes) in inputs {
        hash.update(Sha256::digest(path.as_os_str().as_encoded_bytes()));
        hash.update(Sha256::digest(bytes));
    }
    hash.finalize().into()
}

pub(super) fn check_sources(
    root: &Path,
    app: &api::App,
    native: &api::delivery::linked::Native,
) -> Result<(), String> {
    let receipt = api::live::receipt(app).ok_or("Missing drawing worker")?;
    let (roles, _) = api::live::drawing(app).ok_or("Missing drawing roles")?;
    let selection = live::selection(root, &receipt.package)?;
    let inputs = sources(root, roles.needs_projector_crate())?;
    if source_digest(&inputs, &selection.constructor) != native.sources {
        return Err(
            "The Linux data or projector sources changed. Make a new native release.".into(),
        );
    }
    Ok(())
}

fn io(error: impl std::fmt::Display) -> String {
    format!("Linux drawing build: {error}")
}

fn workspace(
    dir: &Path,
    sdk: &Path,
    inputs: &Sources,
    feature: &str,
    projector: bool,
) -> Result<(), String> {
    let write = |path: &Path, bytes: &[u8]| {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).map_err(io)?;
        fs::write(file, bytes).map_err(io)
    };
    for (path, bytes) in inputs {
        write(path, bytes)?;
    }
    if !projector {
        write(Path::new("projector/src/lib.rs"), b"")?;
    }
    for (name, template) in [
        ("Cargo.toml", HOST),
        ("data/Cargo.toml", DATA),
        ("projector/Cargo.toml", PROJECTOR),
    ] {
        let mut manifest = template
            .replace("FEATURE", feature)
            .parse::<toml::Table>()
            .map_err(io)?;
        for (_, dep) in manifest["dependencies"].as_table_mut().unwrap().iter_mut() {
            if let Some(path) = dep["path"].as_str().unwrap().strip_prefix("sdk/") {
                dep["path"] = toml::Value::try_from(sdk.join(path)).map_err(io)?;
            }
        }
        write(
            Path::new(name),
            toml::to_string(&manifest).map_err(io)?.as_bytes(),
        )?;
    }
    Ok(())
}

struct Build<'a> {
    sdk: &'a Path,
    dir: &'a Path,
    target: &'a Path,
    release: bool,
    projector: bool,
}

impl Build<'_> {
    fn compile(&self, bin: &str, output_path: PathBuf) -> Result<(), String> {
        let Self {
            sdk,
            dir,
            target,
            release,
            projector,
        } = *self;
        let mut cmd = Command::new("cargo");
        let compiler = include_str!("../../../../rust-toolchain.toml")
            .parse::<toml::Table>()
            .map_err(io)?;
        cmd.current_dir("/").env_clear();
        for key in [
            "HOME",
            "PATH",
            "TMPDIR",
            "RUSTUP_HOME",
            "LD_LIBRARY_PATH",
            "PKG_CONFIG",
            "PKG_CONFIG_PATH",
            "PKG_CONFIG_SYSROOT_DIR",
            "EXACT_SPIRV_VAL",
            "CARGO_BUILD_JOBS",
        ] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        cmd.env("RUSTFLAGS", "--cfg exact_canvas_draw --cfg exact_app_calls")
            .env(
                "EXACT_VULKAN_MANIFEST_SHA256",
                fs::read_to_string(sdk.join("canvas.sha256"))
                    .map_err(io)?
                    .trim(),
            )
            .env("CARGO_HOME", dir.join("cargo-home"))
            .arg(format!(
                "+{}",
                compiler["toolchain"]["channel"].as_str().unwrap()
            ))
            .args([
                "build",
                "--frozen",
                "--quiet",
                "--config",
                "source.crates-io.replace-with='sdk'",
                "--config",
            ])
            .arg(format!(
                "source.sdk.directory={}",
                toml::Value::try_from(sdk.join("vendor")).map_err(io)?
            ))
            .arg("--manifest-path")
            .arg(dir.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(target)
            .args(["--bin", bin]);
        if release {
            cmd.arg("--release");
        }
        if projector {
            cmd.args(["--features", "projector"]);
        }
        let output = cmd.output().map_err(io)?;
        if !output.status.success() {
            return Err(io(String::from_utf8_lossy(&output.stderr)));
        }
        fs::copy(
            target
                .join(if release { "release" } else { "debug" })
                .join(bin),
            output_path,
        )
        .map_err(io)?;
        Ok(())
    }
}

// Both binaries compile the same immutable snapshot. Only the launcher uses
// the projector. The worker speaks the ordinary query carrier protocol.
pub(super) fn link(
    root: &Path,
    app: &api::App,
    plan: &exact_plan::Plan,
    release: bool,
    out: &Path,
    updates: Option<(&mut updates::Package, &str)>,
) -> Result<(), String> {
    let receipt = api::live::receipt(app).ok_or("Missing drawing worker")?;
    let (roles, page) = api::live::drawing(app).ok_or("Missing drawing roles")?;
    let selected = live::selection(root, &receipt.package)?;
    if !selected.drawing {
        return Err("Restore the declared drawing export.".into());
    }
    let projector = roles.needs_projector_crate();
    let inputs = sources(root, projector)?;
    let sdk = selected.sdk.canonicalize().map_err(io)?;
    let (lock, feature, launch) = if page {
        (
            "DrawingPage.lock",
            "page-activities",
            "installed_vulkan_page",
        )
    } else {
        ("Drawing.lock", "vulkan-canvas", "installed_vulkan")
    };
    let (lock, feature, launch) = if let Some((update, _)) = &updates {
        let features = if update.live() {
            format!(r#"{feature}","signed-network","signed-live"#)
        } else {
            format!(r#"{feature}","signed-network"#)
        };
        (
            lock.replace(".lock", "Updates.lock"),
            features,
            "updated_vulkan",
        )
    } else {
        (lock.to_owned(), feature.to_owned(), launch)
    };
    let lock = fs::read(sdk.join(&lock))
        .map_err(|e| format!("Install a matching Linux SDK with {lock}: {e}"))?;
    if fs::read(sdk.join("rust-toolchain.toml")).map_err(io)?
        != include_bytes!("../../../../rust-toolchain.toml")
    {
        return Err("Linux drawing SDK requires a different Rust toolchain.".into());
    }
    let sdk_id = providers::sdk_identity(&sdk).map_err(io)?;
    let target = root
        .join("target/exact-linux/drawing")
        .join(exact_delivery::encode_hex(sdk_id));
    fs::create_dir_all(&target).map_err(io)?;
    let target = target.canonicalize().map_err(io)?;
    let guard = fs::File::create(target.join("build.lock")).map_err(io)?;
    guard.lock().map_err(io)?;
    let tmp = tempfile::tempdir().map_err(io)?;
    let dir = tmp.path();
    workspace(dir, &sdk, &inputs, &feature, projector)?;
    fs::write(dir.join("Cargo.lock"), lock).map_err(io)?;
    let unit = &selected.constructor;
    let queries = format!("fn main() {{ exact_engine_carrier::serve(app_data::{unit}); }}");
    fs::write(dir.join("queries.rs"), queries).map_err(io)?;
    let projection = if roles.projector.is_some() {
        "Some(Box::new(projector::Projection))"
    } else {
        "None"
    };
    let (launch, hosts) = if roles.artwork.is_some() {
        let hosts = format!(
            "canvas::Hosts{{projector:{projection},artwork:Some(Box::new(projector::Composition))}}"
        );
        (format!("{launch}_with_hosts"), hosts)
    } else {
        (launch.to_owned(), projection.to_owned())
    };
    let checksum = if updates.is_some() {
        ""
    } else {
        r#"include_bytes!("checksum.bin"),"#
    };
    let launcher = format!(
        r#"
use exact_linux::desktop::canvas;
fn main()->Result<(),String>{{
    canvas::{launch}::<_,canvas::Motion>({checksum}canvas::BackingScale::Window,||{{
        (app_data::{unit},{hosts})
    }})
}}
"#
    );
    fs::write(dir.join("presenter.rs"), launcher).map_err(io)?;

    let build = Build {
        sdk: &sdk,
        dir,
        target: &target,
        release,
        projector,
    };
    build.compile("queries", out.join(api::live::FILE))?;
    if updates.is_none() {
        let mut bound = app.clone();
        api::live::seal(&mut bound, plan, &out.join(api::live::FILE))?;
        let bytes = api::encode(&bound, plan)?;
        fs::write(dir.join("checksum.bin"), &bytes[..32]).map_err(io)?;
        fs::write(out.join("app.exact"), bytes).map_err(io)?;
    }
    build.compile("presenter", out.join("app"))?;
    if let Some((package, version)) = updates {
        use api::delivery::linked::{measure, Native};
        package.bind(
            out,
            app,
            plan,
            Native {
                sources: source_digest(&inputs, unit),
                version: version.to_owned(),
                presenter: measure(fs::File::open(out.join("app")).map_err(io)?)?,
                worker: measure(fs::File::open(out.join(api::live::FILE)).map_err(io)?)?,
            },
        )?;
    }
    if live::selection(root, &receipt.package)? != selected
        || sources(root, projector)? != inputs
        || providers::sdk_identity(&sdk).map_err(io)? != sdk_id
    {
        return Err("Drawing inputs changed during the build. Build again.".into());
    }
    let probe = Command::new(out.join("app"))
        .arg("--protocol")
        .output()
        .map_err(io)?;
    if !probe.status.success()
        || String::from_utf8_lossy(&probe.stdout).trim()
            != api::Provider::DrawingActivities.protocol()
    {
        return Err("The drawing SDK and CLI protocols do not match.".into());
    }
    Ok(())
}
