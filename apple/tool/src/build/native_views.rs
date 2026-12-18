//! App-owned Apple Swift native module/view discovery (`modules/apple/*.swift`, `LLP 1024`).
//! Confines every discovered source file inside `app_dir/modules/apple/` and never leaks
//! native-view symbols into apps that declare no `NativeView` nodes (`P9`, `P12`).
pub mod calls;
mod frameworks;
pub use frameworks::sign_frameworks;
pub mod local;
pub mod reuse;
mod routes;
mod sdk;
mod views;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Generated `Links.swift` hooks bridging `SessionView` call sites to `NativeViewHost.swift`.
pub const NATIVE_VIEW_HOOKS: &str = "\
@MainActor @inline(__always) func nativeViewType(_ view: SessionView) -> UIView.Type? { SceneNativeViewContainer.self }\n\
@MainActor func frameNewNativeView(_ host: SessionView, _ view: UIView, _ frame: CGRect) -> Bool {\n\
  guard let box = view as? SceneNativeViewContainer, box.superview == nil else { return false }\n\
  host.frameView(box, frame)\n\
  box.fitChild()\n\
  return true\n\
}\n\
@MainActor @inline(__always) func nativeViewFace(_ view: SessionView, _ id: UInt32) {\n\
  do { try view.syncNativeViewFace(id) }\n\
  catch { view.refuse(String(describing: error)) }\n\
}\n\
@MainActor @inline(__always) func clipNativeViewCornersHook(_ view: SessionView, _ id: UInt32, _ layer: CALayer?) { view.clipNativeViewCorners(id, layer) }\n\
@MainActor @inline(__always) func isNativeViewHook(_ view: SessionView, _ child: UIView) -> Bool { child is SceneNativeViewContainer }\n\
@MainActor @inline(__always) func retireNativeView(_ view: SessionView, _ child: UIView) { view.retireNativeViewChild(child) }\n\
@MainActor @inline(__always) func disposeNativeViews(_ view: SessionView) { view.disposeAllNativeViews() }\n\
@MainActor @inline(__always) func resetRecycledNativeView(_ view: SessionView, _ child: UIView) { view.resetRecycledNativeViewChild(child) }\n\
@MainActor @inline(__always) func syncNativeAccessoryMaskHook(_: SessionView, _ view: UIView, _ adopted: Bool) -> Bool { guard let box = view as? SceneNativeViewContainer else { return false }; box.setAccessoryAdopted(adopted); return true }\n";

/// Exercise the production graph for a simulator slice.
#[cfg(test)]
fn link_frameworks(
    app_dir: &Path,
    sdk: &str,
    bundle: &Path,
    args: &mut Vec<String>,
) -> Result<(), String> {
    let mut graph = sdk::Graph::default();
    graph.frameworks(&app_dir.join("modules/apple"), sdk)?;
    graph.link(bundle, "arm64-apple-ios17.0-simulator", args)
}

/// Return sorted canonical paths to `modules/apple/*.swift` confined inside `app_dir/modules/apple`.
pub fn discover_swift_sources(app_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mod_dir = app_dir.join("modules/apple");
    if !mod_dir.exists() {
        return Ok(Vec::new());
    }
    let app_canon = app_dir
        .canonicalize()
        .map_err(|e| format!("cannot canonicalize app dir {}: {e}", app_dir.display()))?;
    let base = mod_dir
        .canonicalize()
        .map_err(|e| format!("cannot open modules/apple: {e}"))?;
    if base == app_canon || !base.starts_with(&app_canon) {
        return Err("modules/apple escapes the app directory".into());
    }
    if !base.is_dir() {
        return Err("modules/apple must be a directory".into());
    }
    let mut out = Vec::new();
    walk_swift(&base, &base, &mut BTreeSet::new(), &mut out)?;
    out.sort();
    Ok(out)
}

fn walk_swift(
    base: &Path,
    dir: &Path,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if !seen.insert(dir.to_path_buf()) {
        return Err(format!(
            "remove the cycle or duplicate directory in modules/apple at {}",
            dir.display()
        ));
    }
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("cannot read directory entry: {e}"))?;
    for entry in entries {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        let canon = path
            .canonicalize()
            .map_err(|e| format!("cannot resolve {}: {e}", path.display()))?;
        if !canon.starts_with(base) {
            return Err(format!(
                "modules/apple file {} escapes modules/apple",
                path.display()
            ));
        }
        if path.is_symlink() {
            if seen.contains(&canon) {
                return Err(format!(
                    "remove the directory cycle in modules/apple at {}",
                    path.display()
                ));
            }
            return Err(format!(
                "native Swift source {} may not be a symlink",
                path.display()
            ));
        }
        // The launch module named "apple" lives under the view source root.
        if canon.starts_with(base.join("apple/launch")) {
            continue;
        }
        if canon.is_dir() && !(dir == base && (name == "Frameworks" || name == "SDK")) {
            walk_swift(base, &canon, seen, out)?;
        } else if canon.is_file() && canon.extension().is_some_and(|e| e == "swift") {
            out.push(canon);
        }
    }
    Ok(())
}

/// Discover and validate app-owned Apple native view Swift sources for `plan`.
pub(crate) fn select(
    plan: &exact_plan::Plan,
    app_dir: &Path,
    canvas: bool,
    resident: bool,
) -> Result<local::Packages, String> {
    let mut packages = local::resolve(plan, app_dir, exact_module_schema::Target::Ios)?;
    packages.resident = resident;
    if !packages.selected() {
        return Ok(packages);
    }
    if canvas {
        return Err(
            "plans combining Canvas and app-owned native views are not yet supported on Apple"
                .into(),
        );
    }
    if resident {
        return Err("resident iOS sessions cannot link app-owned Swift native views; build a standalone iOS app instead".into());
    }
    Ok(packages)
}

#[cfg(test)]
mod framework_tests {
    use super::*;

    #[test]
    fn swift_package_sources_stay_out_of_the_app_module() {
        let app = tempfile::tempdir().unwrap();
        let base = app.path().join("modules/apple");
        let package = base.join("SDK/Tiles");
        fs::create_dir_all(package.join("Sources")).unwrap();
        fs::write(package.join("Package.swift"), "").unwrap();
        fs::write(package.join("Sources/Tiles.swift"), "").unwrap();
        fs::write(base.join("View.swift"), "").unwrap();
        assert_eq!(
            discover_swift_sources(app.path()).unwrap(),
            [base.join("View.swift").canonicalize().unwrap()]
        );
    }

    #[test]
    fn only_link_the_selected_sdk_and_copy_its_resources() {
        let app = tempfile::tempdir().unwrap();
        let bundle = tempfile::tempdir().unwrap();
        let base = app.path().join("modules/apple/Frameworks");
        for sdk in ["iphoneos", "iphonesimulator"] {
            let dir = base.join(sdk).join("Tiles.framework");
            fs::create_dir_all(dir.join("Tiles.bundle")).unwrap();
            fs::write(dir.join("Tiles"), b"!<arch>\n").unwrap();
            fs::write(dir.join("Tiles.bundle/icon"), sdk).unwrap();
            fs::write(dir.join("internal.swift"), "").unwrap();
        }
        assert!(discover_swift_sources(app.path()).unwrap().is_empty());
        let mut args = vec![];
        link_frameworks(app.path(), "iphonesimulator", bundle.path(), &mut args).unwrap();
        assert!(args.ends_with(&["-framework".into(), "Tiles".into()]));
        assert_eq!(
            fs::read_to_string(bundle.path().join("Tiles.bundle/icon")).unwrap(),
            "iphonesimulator"
        );
        let duplicate = base.join("iphonesimulator/Other.framework/Tiles.bundle");
        fs::create_dir_all(&duplicate).unwrap();
        fs::write(duplicate.parent().unwrap().join("Other"), b"!<arch>\n").unwrap();
        assert!(link_frameworks(app.path(), "iphonesimulator", bundle.path(), &mut args).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn versioned_archives_own_resources_only_at_their_real_version() {
        use std::os::unix::fs::symlink;
        let app = tempfile::tempdir().unwrap();
        let root = app.path();
        let base = root.join("Frameworks/macosx/StaticMap.framework");
        let version = base.join("Versions/A");
        let target = root.join("Contents/Resources");
        fs::create_dir_all(version.join("Resources/Map.bundle")).unwrap();
        fs::write(version.join("Resources/Map.bundle/marker"), "map").unwrap();
        fs::write(version.join("StaticMap"), b"!<arch>\n").unwrap();
        symlink("A", base.join("Versions/Current")).unwrap();
        symlink("Versions/Current/StaticMap", base.join("StaticMap")).unwrap();
        let link = || {
            let mut graph = sdk::Graph::default();
            graph.frameworks(root, "macosx")?;
            graph.link(&target, "arm64-apple-macos14", &mut vec![])
        };
        symlink("Versions/A/Resources", base.join("Resources")).unwrap();
        assert!(link().is_err());
        fs::remove_file(base.join("Resources")).unwrap();
        symlink("Versions/Current/Resources", base.join("Resources")).unwrap();
        link().unwrap();
        assert!(target.join("Map.bundle/marker").is_file());
        assert!(!root.join("Contents/Frameworks").exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sdk_rejects_an_unloadable_framework_and_embeds_only_the_requested_slice() {
        use std::process::Command;
        let app = tempfile::tempdir().unwrap();
        let root = app.path();
        let dir = root.join("modules/apple/Frameworks/iphonesimulator/Tiles.framework");
        let bundle = root.join("Demo.app");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Info.plist"),r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleExecutable</key><string>Tiles</string><key>CFBundleIdentifier</key><string>dev.tiles</string><key>CFBundlePackageType</key><string>FMWK</string><key>CFBundleVersion</key><string>1</string></dict></plist>"#).unwrap();
        let source = root.join("tiles.c");
        fs::write(&source, "int tiles(void) {return 7;}").unwrap();
        let binary = dir.join("Tiles");
        let compile = |sdk: &str, triple: &str, install_name: &str, dep: Option<&Path>| {
            let mut build = Command::new("xcrun");
            build
                .args([
                    "--sdk",
                    sdk,
                    "clang",
                    "-target",
                    triple,
                    "-dynamiclib",
                    "-install_name",
                    install_name,
                    "-o",
                ])
                .arg(&binary)
                .arg(&source);
            if let Some(dep) = dep {
                build
                    .arg("-Xlinker")
                    .arg("-needed_library")
                    .arg("-Xlinker")
                    .arg(dep);
            }
            assert!(build.status().unwrap().success());
        };
        let link = || {
            let mut args = vec![];
            link_frameworks(root, "iphonesimulator", &bundle, &mut args)?;
            Ok::<_, String>(args)
        };
        let id = "@rpath/Tiles.framework/Tiles";
        let triple = "arm64-apple-ios17.0-simulator";
        let swift = root.join("Async.swift");
        fs::write(&swift, "public func load() async { await Task.yield() }").unwrap();
        assert!(Command::new("xcrun")
            .args(["--sdk", "iphonesimulator", "swiftc"])
            .args(["-target", "arm64-apple-ios13.0-simulator", "-emit-library"])
            .args(["-Xlinker", "-install_name", "-Xlinker", id])
            .arg(&swift)
            .arg("-o")
            .arg(&binary)
            .status()
            .unwrap()
            .success());
        link().unwrap();
        fs::remove_dir_all(bundle.join("Frameworks")).unwrap();
        compile("iphonesimulator", triple, "/tmp/Tiles", None);
        assert!(link().unwrap_err().contains("@rpath"));
        compile("iphoneos", "arm64-apple-ios17.0", id, None);
        assert!(link().unwrap_err().contains("IOSSIMULATOR"));
        compile("iphonesimulator", "arm64-apple-ios26.0-simulator", id, None);
        assert!(link().unwrap_err().contains("minimum"));
        for dependency in [
            "@rpath/Peer.framework/Peer",
            "@rpath/libswift_Concurrency.dylib",
        ] {
            compile("iphonesimulator", triple, dependency, None);
            let peer = root.join("Peer");
            fs::rename(&binary, &peer).unwrap();
            compile("iphonesimulator", triple, id, Some(&peer));
            assert!(link().unwrap_err().contains(dependency));
        }
        compile(
            "iphonesimulator",
            "x86_64-apple-ios17.0-simulator",
            id,
            None,
        );
        assert!(link().unwrap_err().contains("no arm64 slice"));
        let intel = root.join("intel");
        fs::rename(&binary, &intel).unwrap();
        compile("iphonesimulator", triple, id, None);
        assert!(Command::new("xcrun")
            .args(["lipo", "-create"])
            .arg(&binary)
            .arg(&intel)
            .arg("-output")
            .arg(&binary)
            .status()
            .unwrap()
            .success());
        fs::create_dir_all(dir.join("Nested.framework")).unwrap();
        assert!(link().unwrap_err().contains("Nested.framework"));
        fs::remove_dir(dir.join("Nested.framework")).unwrap();
        fs::create_dir_all(dir.join("Icons.bundle")).unwrap();
        fs::write(dir.join("Icons.bundle/label"), "marker").unwrap();
        let args = link().unwrap();
        assert!(args.iter().any(|a| a == "@executable_path/Frameworks"));
        assert!(!bundle.join("Icons.bundle").exists());
        let embedded = bundle.join("Frameworks/Tiles.framework");
        assert!(embedded.join("Tiles").is_file());
        let arches = Command::new("xcrun")
            .args(["lipo", "-archs"])
            .arg(embedded.join("Tiles"))
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(arches.stdout).unwrap().trim(), "arm64");
        assert_eq!(
            fs::read_to_string(embedded.join("Icons.bundle/label")).unwrap(),
            "marker"
        );
        sign_frameworks(&bundle, "-", false).unwrap();
        let verify = || {
            Command::new("/usr/bin/codesign")
                .arg("--verify")
                .arg(&embedded)
                .output()
                .unwrap()
                .status
                .success()
        };
        assert!(verify());
        fs::write(embedded.join("Icons.bundle/label"), "changed").unwrap();
        assert!(!verify());
        super::super::publication::prepare_bundle(&bundle).unwrap();
        assert!(!embedded.exists());
    }
}
