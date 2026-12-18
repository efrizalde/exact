//! A Mac store can use one local Cargo library on its existing call thread (LLP 1252 D1).
use super::{catalogue, root, strings, Result};
use crate::tool_command;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Clone)]
pub struct Package {
    manifest: PathBuf,
    package: String,
    id: String,
    library: String,
    local_work: Option<PathBuf>,
}

impl Package {
    /// Locate a library without running the project's build scripts during admission.
    pub fn resolve(dir: &Path, package: &str) -> Result<Self> {
        let dir = dir.canonicalize().map_err(|e| e.to_string())?;
        let manifest = dir.join("Cargo.toml");
        if !manifest.is_file() {
            return Err(format!(
                "Add Cargo.toml with a library package {package} beside store.rs."
            )
            .into());
        }
        let args = strings(&[
            "metadata",
            "--format-version=1",
            "--no-deps",
            "--offline",
            "--manifest-path",
            path_text(&manifest)?,
        ]);
        let output = catalogue::run_recipe_command(&root(), tool_command("cargo"), "cargo", &args)?;
        let data: Value =
            serde_json::from_str(&output).map_err(|e| format!("cargo metadata: {e}"))?;
        let local = data["packages"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| {
                p["name"] == package
                    && p["manifest_path"]
                        .as_str()
                        .is_some_and(|path| Path::new(path).starts_with(&dir))
            })
            .ok_or_else(|| format!("Declare {package} in the app's Cargo workspace."))?;
        let library = local["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| {
                t["kind"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|k| k == "lib" || k == "rlib")
            })
            .and_then(|t| t["name"].as_str())
            .ok_or_else(|| format!("Give {package} a Rust library target (lib or rlib)."))?;
        Ok(Self {
            local_work: None,
            manifest,
            package: package.to_owned(),
            id: local["id"]
                .as_str()
                .ok_or("Cargo supplied no package identity")?
                .to_owned(),
            library: library.to_owned(),
        })
    }

    /// Keep arbitrary workspace build scripts and path dependencies local to this app.
    pub fn local_target(&mut self, work: &Path) {
        self.local_work = Some(work.to_owned());
    }

    pub(super) fn link(
        &self,
        out: &Path,
        target: &str,
        deployment: Option<&str>,
        archive: &mut Command,
        recipe: &mut Vec<String>,
    ) -> Result<()> {
        let directory = self
            .local_work
            .as_deref()
            .unwrap_or(out)
            .canonicalize()
            .map_err(|e| e.to_string())?
            .join("rust-mac-data");
        let mut args = strings(&[
            "build",
            "--locked",
            "--offline",
            "--lib",
            "--release",
            "--message-format=json-render-diagnostics",
            "--manifest-path",
            path_text(&self.manifest)?,
            "-p",
            &self.package,
            "--target",
            target,
            "--target-dir",
            path_text(&directory)?,
            "--config",
            "profile.release.panic=\"abort\"",
            "--config",
            if self.local_work.is_some() {
                "profile.release.lto=\"off\""
            } else {
                "profile.release.lto=\"fat\""
            },
            "--config",
            "profile.release.build-override.strip=false",
        ]);
        let mut command = catalogue::device_cargo(&root(), &directory, &mut args)?;
        if let Some(deployment) = deployment {
            command.env("MACOSX_DEPLOYMENT_TARGET", deployment);
        }
        let messages = catalogue::run_recipe_command(&root(), command, "cargo", &args)?;
        let mut directories = BTreeSet::new();
        let (mut library, revision) = self.artifacts(&messages, &mut directories)?;
        // Cargo fingerprints rustflags for every dependency. The slot lock protects
        // this fresh alias until link. Session tracks the store path and rlib digest.
        if self.local_work.is_some() {
            let imports = out.join("imports/data");
            #[cfg(unix)]
            std::os::unix::fs::symlink(&directory, &imports).map_err(|e| e.to_string())?;
            library = import_path(&directory, &imports, &library)?;
            directories = directories
                .iter()
                .map(|path| import_path(&directory, &imports, path))
                .collect::<Result<_>>()?;
            recipe.extend(strings(&[
                "--config",
                "profile.release.lto=\"off\"",
                "--config",
                "profile.release.package.exact-apple-session.codegen-units=16",
                "--config",
                "profile.release.package.exact-apple-inputs.codegen-units=16",
            ]));
        }
        let mut flags = vec![
            "--extern".to_string(),
            format!("{}={}", self.library, path_text(&library)?),
        ];
        // A dependent archive must find the package too. Cargo can put every
        // target in its own build directory rather than a shared deps folder.
        for path in directories {
            flags.push(format!("-Ldependency={}", path_text(&path)?));
        }
        recipe.extend([
            "--config".into(),
            format!(
                "build.rustflags={}",
                toml::Value::try_from(flags).map_err(|e| e.to_string())?
            ),
        ]);
        archive.env("EXACT_MAC_STORE_REVISION", revision);
        Ok(())
    }

    // Cargo cannot track an external library passed through rustflags. Include all
    // target libraries and host proc macros, even when their filenames stay put.
    fn artifacts(
        &self,
        messages: &str,
        directories: &mut BTreeSet<PathBuf>,
    ) -> Result<(PathBuf, String)> {
        let mut library = None;
        let mut inputs = BTreeSet::new();
        for line in messages.lines() {
            let event: Value =
                serde_json::from_str(line).map_err(|e| format!("cargo build: {e}"))?;
            if event["reason"] != "compiler-artifact" {
                continue;
            }
            for file in event["filenames"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                // Resolving the metadata for a derived type also needs the host
                // macro, though it contributes no code to the executable.
                if file.ends_with(".rlib") || file.ends_with(".dylib") {
                    if event["package_id"] == self.id && event["target"]["name"] == self.library {
                        library = Some(PathBuf::from(file));
                    }
                    inputs.insert(PathBuf::from(file));
                }
            }
        }
        let library =
            library.ok_or_else(|| format!("Cargo emitted no rlib for {}.", self.package))?;
        let mut hash = Sha256::new();
        for path in inputs {
            directories.insert(path.parent().ok_or("missing library directory")?.to_owned());
            let mut file =
                fs::File::open(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
            hash.update(
                file.metadata()
                    .map_err(|e| e.to_string())?
                    .len()
                    .to_le_bytes(),
            );
            std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
        }
        Ok((library, format!("{:x}", hash.finalize())))
    }
}

fn import_path(root: &Path, imports: &Path, path: &Path) -> Result<PathBuf> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| "store artifact outside target")?;
    Ok(imports.join(relative))
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| "Mac store paths must be UTF-8".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_imports_reject_artifacts_outside_the_locked_target() {
        let root = Path::new("/app/data");
        let imports = Path::new("/slot/imports/data");
        assert_eq!(
            import_path(root, imports, Path::new("/app/data/deps")).unwrap(),
            imports.join("deps")
        );
        assert!(import_path(root, imports, Path::new("/other/data/deps")).is_err());
    }

    #[test]
    fn seeded_store_rejects_another_packages_library_and_tracks_its_inputs() {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("libjournal.rlib");
        let module = Package {
            local_work: None,
            manifest: root.path().join("Cargo.toml"),
            package: "journal".into(),
            id: "local".into(),
            library: "journal".into(),
        };
        let dependency = root.path().join("build-a/libmodel.rlib");
        let derive = root.path().join("build-b/libderive.dylib");
        for path in [&library, &dependency, &derive] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "first").unwrap();
        }
        let event = |package: &str, name: &str, path: &Path| {
            serde_json::json!({
                "reason": "compiler-artifact", "package_id": package,
                "target":{"name":name}, "filenames": [path]
            })
            .to_string()
        };
        let read = |id| {
            let messages = [
                event(id, "journal", &library),
                event("model", "model", &dependency),
                event("derive", "derive", &derive),
            ]
            .join("\n");
            let mut directories = BTreeSet::new();
            let (path, hash) = module.artifacts(&messages, &mut directories)?;
            assert_eq!(path, library);
            assert_eq!(directories.len(), 3);
            Ok::<_, crate::Failure>(hash)
        };
        assert!(read("other").is_err());
        let old = read("local").unwrap();
        assert_eq!(read("local").unwrap(), old);
        fs::write(&dependency, "other").unwrap();
        let changed = read("local").unwrap();
        assert_ne!(changed, old);
        fs::write(&derive, "other").unwrap();
        assert_ne!(read("local").unwrap(), changed);
    }
}
