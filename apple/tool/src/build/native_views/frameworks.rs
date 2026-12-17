//! Stage the selected Mach-O slices and seal nested code before its enclosing app.
use super::sdk::run;
use crate::strings;
use exact_module_schema::local::mac_framework_alias;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

fn tool(args: &[&str]) -> Result<String, String> {
    run("xcrun", &strings(args)).map_err(|e| format!("{e:?}"))
}

fn version(text: &str) -> Result<[u32; 3], String> {
    let mut result = [0; 3];
    for (i, part) in text.split('.').enumerate() {
        let invalid = || format!("invalid minimum OS version {text:?}");
        *result.get_mut(i).ok_or_else(invalid)? = part.parse().map_err(|_| invalid())?;
    }
    Ok(result)
}

struct Framework<'a> {
    path: &'a Path,
    name: &'a str,
    version: Option<String>,
    arch: &'a str,
    fat: bool,
    id: String,
    dependencies: Vec<String>,
}

fn check_tree(root: &Path, dir: &Path, version: Option<&str>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let member = path
            .file_name()
            .unwrap()
            .to_str()
            .ok_or("non-UTF-8 framework file")?;
        if dir == root.join("Versions") && member != "Current" && Some(member) != version {
            return Err(format!(
                "unexpected extra framework version {}",
                path.display()
            ));
        }
        if path.is_symlink() {
            if version.is_none() {
                return Err(format!("unsupported framework alias {}", path.display()));
            }
            mac_framework_alias(&path)?;
            continue;
        }
        if matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("framework" | "dylib" | "appex" | "xpc" | "app")
        ) {
            return Err(format!(
                "nested component {} must be a separate SDK input",
                path.display()
            ));
        }
        if path.is_dir() {
            check_tree(root, &path, version)?;
        } else if !path.is_file() {
            return Err(format!("expected a file in {}", path.display()));
        }
    }
    Ok(())
}

impl<'a> Framework<'a> {
    fn inspect(path: &'a Path, triple: &'a str) -> Result<Option<Self>, String> {
        let (arch, os) = triple.split_once("-apple-").ok_or("invalid Apple target")?;
        let (platform, minimum) = if let Some(os) = os.strip_prefix("macos") {
            ("MACOS", os)
        } else if let Some(os) = os.strip_prefix("ios") {
            if let Some(os) = os.strip_suffix("-simulator") {
                ("IOSSIMULATOR", os)
            } else {
                ("IOS", os)
            }
        } else {
            return Err(format!("unknown Apple target {triple}"));
        };
        let name = path
            .file_stem()
            .unwrap()
            .to_str()
            .ok_or("non-UTF-8 framework name")?;
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("unsupported framework name {name:?}"));
        }
        let versions = path.join("Versions");
        let current = if versions.exists() {
            if platform != "MACOS" || versions.is_symlink() {
                return Err(format!("expected a flat framework for {platform}"));
            }
            let key = mac_framework_alias(&versions.join("Current"))?;
            for member in [name, "Resources"] {
                mac_framework_alias(&path.join(member))?;
            }
            Some(key.to_str().unwrap().to_owned())
        } else {
            None
        };
        check_tree(path, path, current.as_deref())?;
        let binary = path.join(name);
        let mut prefix = [0; 8];
        fs::File::open(&binary)
            .and_then(|mut f| f.read_exact(&mut prefix))
            .map_err(|e| format!("{}: {e}", binary.display()))?;
        if &prefix == b"!<arch>\n" {
            return Ok(None);
        }
        let input = binary.to_str().ok_or("non-UTF-8 framework path")?;
        let arches = tool(&["lipo", "-archs", input])?;
        if !arches.split_whitespace().any(|a| a == arch) {
            return Err(format!("no {arch} slice for {triple}, found {arches}"));
        }
        let fat = arches.split_whitespace().count() > 1;
        if fat
            && run("/usr/bin/file", &strings(&["-b", input]))
                .map_err(|e| format!("{e:?}"))?
                .contains("ar archive")
        {
            return Ok(None);
        }
        let id = match &current {
            Some(v) => format!("@rpath/{name}.framework/Versions/{v}/{name}"),
            None => format!("@rpath/{name}.framework/{name}"),
        };
        if tool(&["otool", "-arch", arch, "-D", input])?.lines().nth(1) != Some(id.as_str()) {
            return Err(format!("expected a dynamic library with install name {id}"));
        }
        let commands = tool(&["vtool", "-arch", arch, "-show-build", input])?;
        let field = |key| {
            commands.lines().find_map(|row| {
                let mut parts = row.split_whitespace();
                (parts.next() == Some(key)).then(|| parts.next()).flatten()
            })
        };
        if field("platform") != Some(platform) {
            return Err(format!(
                "expected {platform} for {triple}, found {:?}",
                field("platform")
            ));
        }
        let minos = field("minos").ok_or("missing minimum OS in framework")?;
        let deployment = version(minimum)?;
        if version(minos)? > deployment {
            return Err(format!(
                "framework minimum OS {minos} exceeds the app's {minimum}"
            ));
        }
        let system_concurrency =
            matches!(platform, "IOSSIMULATOR" | "IOS") && deployment >= [15, 0, 0];
        let dependencies = tool(&["otool", "-arch", arch, "-L", input])?
            .lines()
            .skip(2)
            .map(str::trim)
            .filter_map(|row| {
                let name = row
                    .split_once(" (compatibility")
                    .map_or(row, |(name, _)| name);
                let system = name.starts_with("/usr/lib/")
                    || name.starts_with("/System/Library/")
                    || (system_concurrency
                        && name == "@rpath/libswift_Concurrency.dylib"
                        && row.ends_with(", weak)"));
                (!system).then(|| name.to_owned())
            })
            .collect();
        let plist = path.join(if current.is_some() {
            "Resources/Info.plist"
        } else {
            "Info.plist"
        });
        let info = run(
            "/usr/bin/plutil",
            &strings(&["-convert", "json", "-o", "-", plist.to_str().unwrap()]),
        )
        .map_err(|e| format!("{e:?}"))?;
        let info: serde_json::Value = serde_json::from_str(&info).map_err(|e| e.to_string())?;
        if info["CFBundleExecutable"] != name
            || info["CFBundlePackageType"] != "FMWK"
            || info["CFBundleIdentifier"]
                .as_str()
                .is_none_or(str::is_empty)
        {
            return Err(format!("expected CFBundleExecutable {name}, CFBundlePackageType FMWK and a bundle identifier"));
        }
        Ok(Some(Self {
            path,
            name,
            version: current,
            arch,
            fat,
            id,
            dependencies,
        }))
    }

    fn stage(&self, root: &Path) -> Result<(), String> {
        let copy = root.join(self.path.file_name().unwrap());
        if copy.is_symlink() || copy.exists() {
            return Err(format!(
                "framework destination already exists: {}",
                copy.display()
            ));
        }
        super::super::resident::copy_dir(self.path, &copy, false)?;
        let base = if let Some(v) = &self.version {
            #[cfg(unix)]
            {
                use std::os::unix::fs::symlink;
                symlink(v, copy.join("Versions/Current")).map_err(|e| e.to_string())?;
                for item in [self.name, "Resources"] {
                    symlink(Path::new("Versions/Current").join(item), copy.join(item))
                        .map_err(|e| e.to_string())?;
                }
            }
            copy.join("Versions").join(v)
        } else {
            copy
        };
        for item in ["Headers", "PrivateHeaders", "Modules", "_CodeSignature"] {
            let dir = base.join(item);
            if dir.is_dir() {
                fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
            }
        }
        if self.fat {
            tool(&[
                "lipo",
                self.path.join(self.name).to_str().unwrap(),
                "-thin",
                self.arch,
                "-output",
                base.join(self.name).to_str().unwrap(),
            ])?;
        }
        Ok(())
    }
}

pub(super) fn embed(
    paths: &BTreeMap<String, PathBuf>,
    resources: &Path,
    triple: &str,
    args: &mut Vec<String>,
) -> Result<Vec<PathBuf>, String> {
    let mut dynamic = Vec::new();
    let mut archives = Vec::new();
    for path in paths.values() {
        match Framework::inspect(path, triple).map_err(|e| format!("{}: {e}", path.display()))? {
            Some(framework) => dynamic.push(framework),
            None if path.join("Versions").is_dir() => {
                let versions = path.join("Versions");
                let key = mac_framework_alias(&versions.join("Current"))?;
                archives.push(versions.join(key).join("Resources"));
            }
            None => archives.push(path.clone()),
        }
    }
    if !dynamic.is_empty() {
        let (base, rpath) = if triple.contains("-apple-macos") {
            (
                resources.parent().ok_or("expected Contents/Resources")?,
                "@executable_path/../Frameworks",
            )
        } else {
            (resources, "@executable_path/Frameworks")
        };
        let root = base.join("Frameworks");
        if root.is_symlink() {
            return Err("framework destination may not be a symlink".into());
        }
        for framework in &dynamic {
            for required in &framework.dependencies {
                if !dynamic.iter().any(|dep| dep.id == *required) {
                    return Err(format!(
                        "{} requires {required}. Supply the selected platform framework next to it.",
                        framework.path.display()
                    ));
                }
            }
            framework.stage(&root)?;
        }
        args.extend(strings(&["-Xlinker", "-rpath", "-Xlinker", rpath]));
    }
    Ok(archives)
}

/// The app's entitlements apply only to its executable. Each nested image
/// gets the same signing identity before the outer signature seals it.
pub fn sign_frameworks(base: &Path, identity: &str, hardened: bool) -> Result<(), String> {
    for path in super::sdk::entries(&base.join("Frameworks"))? {
        if !path.extension().is_some_and(|e| e == "framework") {
            return Err(format!("unexpected embedded code {}", path.display()));
        }
        let mut args = strings(&["--force", "--sign", identity]);
        if hardened {
            args.extend(strings(&["--options", "runtime", "--timestamp"]));
        }
        args.push(path.display().to_string());
        run("/usr/bin/codesign", &args).map_err(|e| format!("sign {}: {e:?}", path.display()))?;
    }
    Ok(())
}
