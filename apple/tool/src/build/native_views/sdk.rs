//! Resolve one static SwiftPM graph and one set of resources per Apple app.
use super::local::Build;
use crate::strings;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn run(program: &str, args: &[String]) -> crate::Result<String> {
    crate::run_in(Path::new("."), program, args)
}

#[derive(Clone, Default)]
pub(super) struct Graph {
    packages: BTreeMap<String, PathBuf>,
    frameworks: BTreeMap<String, PathBuf>,
    bundles: BTreeMap<String, PathBuf>,
}

pub(super) fn entries(dir: &Path) -> Result<Vec<PathBuf>, String> {
    if dir.is_symlink() {
        return Err(format!("{} may not be a symlink", dir.display()));
    }
    if !dir.try_exists().map_err(|e| e.to_string())? {
        return Ok(Vec::new());
    }
    let mut result = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.file_name().unwrap().to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_symlink() {
            return Err(format!("{} may not be a symlink", path.display()));
        }
        result.push(path);
    }
    result.sort();
    Ok(result)
}

fn unique(map: &mut BTreeMap<String, PathBuf>, path: &Path, kind: &str) -> Result<(), String> {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("Swift SDK inputs must use UTF-8 names")?;
    let key = name.to_ascii_lowercase();
    if let Some(other) = map.get(&key) {
        return Err(format!(
            "duplicate {kind} {name}: {} and {}",
            other.display(),
            path.display()
        ));
    }
    map.insert(key, path.to_owned());
    Ok(())
}

impl Graph {
    pub(super) fn has_packages(&self) -> bool {
        !self.packages.is_empty()
    }

    pub(super) fn select(&mut self, provider: &Path) -> Result<(), String> {
        for package in entries(&provider.join("SDK"))? {
            let manifest = package.join("Package.swift");
            let name = package.file_name().unwrap().to_string_lossy();
            if !manifest.is_file()
                || manifest.is_symlink()
                || !name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            {
                return Err(format!(
                    "{} needs SDK/<LibraryName>/Package.swift",
                    provider.display()
                ));
            }
            unique(&mut self.packages, &package, "Swift package")?;
        }
        self.resources(&provider.join("Resources"))
    }

    fn resources(&mut self, dir: &Path) -> Result<(), String> {
        for path in entries(dir)? {
            if path.is_dir() && path.extension().is_some_and(|e| e == "bundle") {
                unique(&mut self.bundles, &path, "resource bundle")?;
            }
        }
        Ok(())
    }

    pub(super) fn frameworks(&mut self, provider: &Path, sdk: &str) -> Result<(), String> {
        let directory = provider.join("Frameworks");
        if directory.is_symlink() {
            return Err(format!("{} may not be a symlink", directory.display()));
        }
        for path in entries(&directory.join(sdk))? {
            if path.extension().is_some_and(|ext| ext == "framework") {
                unique(&mut self.frameworks, &path, "framework")?;
            }
        }
        Ok(())
    }

    pub(super) fn link(
        &mut self,
        bundle: &Path,
        triple: &str,
        args: &mut Vec<String>,
    ) -> Result<(), String> {
        for archive in super::frameworks::embed(&self.frameworks, bundle, triple, args)? {
            self.resources(&archive)?;
        }
        let mut roots = BTreeSet::new();
        for path in self.frameworks.values() {
            roots.insert(path.parent().unwrap());
        }
        for root in roots {
            args.extend(["-F".into(), root.display().to_string()]);
        }
        if !self.frameworks.is_empty() {
            args.extend(strings(&["-Xlinker", "-ObjC"]));
        }
        for path in self.frameworks.values() {
            args.extend([
                "-framework".into(),
                path.file_stem().unwrap().to_string_lossy().into_owned(),
            ]);
        }
        for source in self.bundles.values() {
            let target = bundle.join(source.file_name().unwrap());
            if target.is_symlink() {
                return Err("resource bundle destination is a symlink".into());
            }
            if target.is_dir() {
                fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
            }
            super::super::resident::copy_dir(source, &target, false)?;
        }
        Ok(())
    }

    pub(super) fn build(
        &mut self,
        ctx: &Build<'_>,
        lock: &Path,
        links: &mut Vec<String>,
    ) -> Result<Vec<String>, String> {
        if self.packages.is_empty() {
            return Ok(vec![]);
        }
        let root = ctx.out.join("AppSDK");
        let sources = root.join("Sources/ExactAppSDK");
        fs::create_dir_all(&sources).map_err(|e| e.to_string())?;
        let mut dependencies = Vec::new();
        let mut products = Vec::new();
        for dir in self.packages.values() {
            let name = dir.file_name().unwrap().to_str().unwrap();
            let abs = dir.canonicalize().map_err(|e| e.to_string())?;
            let path = abs.to_str().ok_or("Swift package path must be UTF-8")?;
            dependencies.push(format!(".package(path: {path:?})"));
            products.push(format!(".product(name: {name:?}, package: {name:?})"));
        }
        let os = ctx
            .triple
            .split("-apple-")
            .nth(1)
            .ok_or("invalid Apple triple")?;
        let (platform, version) = if let Some(ios) = os.strip_prefix("ios") {
            ("iOS", ios.strip_suffix("-simulator").unwrap_or(ios))
        } else {
            (
                "macOS",
                os.strip_prefix("macos").ok_or("unsupported Apple target")?,
            )
        };
        let manifest = format!(
            r#"// swift-tools-version: 6.0
import PackageDescription
let package = Package(
  name: "ExactAppSDK", platforms: [.{platform}({version:?})],
  products: [.library(name: "ExactAppSDK", type: .static, targets: ["ExactAppSDK"])],
  dependencies: [{}],
  targets: [.target(name: "ExactAppSDK", dependencies: [{}])]
)
"#,
            dependencies.join(", "),
            products.join(", ")
        );
        for (path, bytes) in [
            (root.join("Package.swift"), manifest.as_str()),
            (sources.join("Anchor.swift"), "enum ExactAppSDK {}\n"),
        ] {
            if fs::read_to_string(&path).as_deref().ok() != Some(bytes) {
                fs::write(path, bytes).map_err(|e| e.to_string())?;
            }
        }
        let copied = root.join("Package.resolved");
        if lock.is_symlink() {
            return Err(format!("{} may not be a symlink", lock.display()));
        }
        if lock.is_file() {
            fs::copy(lock, &copied).map_err(|e| e.to_string())?;
        } else if copied.is_file() {
            fs::remove_file(copied).map_err(|e| e.to_string())?;
        }
        let mut args = strings(&[
            "swift",
            "build",
            "--package-path",
            &root.display().to_string(),
            "--configuration",
            "release",
            "--disable-automatic-resolution",
            "--product",
            "ExactAppSDK",
            "--triple",
            ctx.triple,
            "--sdk",
            ctx.sdk,
        ]);
        run("xcrun",&args).map_err(|e|format!("Swift SDK graph for {} failed. Check modules/Package.resolved and the library products. {e:?}",ctx.triple))?;
        args.push("--show-bin-path".into());
        let bin = PathBuf::from(run("xcrun", &args).map_err(|e| format!("{e:?}"))?);
        let archive = bin.join("libExactAppSDK.a");
        if !archive.is_file() {
            return Err(format!("missing SwiftPM archive {}", archive.display()));
        }
        links.push(archive.display().to_string());
        // The static archive does not carry SwiftPM’s linker settings for C++ targets.
        links.push("-lc++".into());
        self.resources(&bin)?;
        let mut search = vec!["-I".into(), bin.display().to_string()];
        if bin.join("Modules").is_dir() {
            search.extend(["-I".into(), bin.join("Modules").display().to_string()]);
        }
        Ok(search)
    }
}
