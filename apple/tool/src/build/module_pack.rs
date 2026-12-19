//! Relocatable, app-independent Swift and core objects for local module development.
use super::*;
use exact_apple_stamp::host_manifest::{sha256_hex, HostPackManifest};

const FILES: &[&str] = &[
    "ExactHost.o",
    "libExactSession.a",
    "libExactModules.a",
    "libExactAppModules.a",
    "libExactVectors.a",
    "libExactClipboardAdapter.a",
    "ExactModules.swiftmodule",
    "ExactAppModules.swiftmodule",
    "ExactModules.swiftinterface",
    "ExactAppModules.swiftinterface",
];

#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Index {
    abi: u32,
    commit: String,
    target: String,
    files: BTreeMap<String, String>,
}

impl Index {
    fn read(dir: &Path, manifest: &HostPackManifest) -> Result<Self> {
        let mut files = BTreeMap::new();
        for name in FILES {
            let path = dir.join(name);
            let bytes =
                exact_apple_stamp::fs_confined::read_no_follow(&path).map_err(|e| e.to_string())?;
            files.insert(name.to_string(), sha256_hex(&bytes));
        }
        Ok(Self {
            abi: 1,
            commit: manifest.commit.clone(),
            target: manifest.target.clone(),
            files,
        })
    }
}

pub(super) fn pack(out: &Path, manifest: &HostPackManifest, simulator: bool) -> Result<()> {
    let dir = out.join("apple/modules");
    // Exercise both directions of the registration ABI. The sample's providers,
    // registration, resources and plan are never part of the published kit.
    build_at(
        Options::release(simulator),
        ("module-host", &root().join("apps/frame/app.contract")),
        false,
        false,
        None,
        BuildAction::ModuleHost(&dir),
        None,
    )?;
    let index = Index::read(&dir, manifest)?;
    fs::write(
        dir.join("index.json"),
        serde_json::to_vec_pretty(&index).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn export(out: &Path, session: &Path, dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for name in FILES {
        let source = if *name == "libExactSession.a" {
            session.to_owned()
        } else {
            out.join(name)
        };
        fs::copy(&source, dir.join(name)).map_err(|e| format!("{}: {e}", source.display()))?;
    }
    Ok(())
}

use crate::run_in;
use exact_apple_stamp::{
    fs_confined::{join_confined, read_no_follow},
    stamp::LinkInput,
    SdkTarget, StampError,
};

fn checked_dir(root: &Path, host: &HostPackManifest) -> Result<PathBuf> {
    let dir = join_confined(root, Path::new("apple/modules")).map_err(|e| e.to_string())?;
    let bytes = read_no_follow(&dir.join("index.json")).map_err(|_| {
        "this iOS development host has no module SDK; install a toolchain with local Swift module support"
    })?;
    let expected: Index = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if Index::read(&dir, host)? != expected {
        return Err("module SDK target, revision, ABI or file digest differs from the selected host; reinstall the matching iOS part".into());
    }
    for entry in fs::read_dir(&dir).map_err(|e| e.to_string())? {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        if name != "index.json" && !expected.files.contains_key(name.to_string_lossy().as_ref()) {
            return Err(format!("unexpected module SDK input {name:?}").into());
        }
    }
    Ok(dir)
}

/// Xcode compiles the selected Swift providers and registration in a fresh
/// directory. Only the compiler's import cache lives across builds.
pub fn link(input: LinkInput<'_>) -> std::result::Result<(), StampError> {
    link_app(input).map_err(|e| StampError::new("stamp.module-link", e.to_string()))
}

fn link_app(input: LinkInput<'_>) -> Result<()> {
    let LinkInput {
        request,
        host,
        plan,
        manifest,
        bundle,
        plist,
    } = input;
    let simulator = request.sdk == SdkTarget::Simulator;
    let app = request.app_dir;
    let dir = checked_dir(request.host_pack_dir, host)?;
    crate::admit::admit_ios_plan(plan, app, false).map_err(|errs| {
        errs.into_iter()
            .map(|e| e.message)
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    if crate::selection::needs_tier2_text(plan) {
        return Err("the installed module host cannot present Tier-2 text".into());
    }
    let packages = native_views::local::ios(plan, app)?;
    let (triple, minimum) = swift_link::deployment_target(simulator, Some(manifest))?;
    plist.minimum_os = minimum;
    plist.usage_descriptions.extend(packages.purposes.clone());
    plist.authentication_schemes = packages.callbacks.iter().cloned().collect();
    for scheme in packages.url_schemes() {
        plist.add_url_scheme(&scheme);
    }
    let work = bundle
        .parent()
        .ok_or("missing staging directory")?
        .join("swift");
    let cache = app.join(".exact/ios-cache").join(request.sdk.as_str());
    let (_, sdk_name, _) = catalogue::names(simulator);
    let sdk = run_in(
        app,
        "xcrun",
        &strings(&["--sdk", sdk_name, "--show-sdk-path"]),
    )?;
    let ctx = native_views::local::Build {
        out: &work,
        cache: &cache,
        resources: bundle,
        sdk: &sdk,
        sdk_name,
        triple: &triple,
        has_exact_modules: exact_apple_stamp::clipboard_writer(plan, &manifest.json)?,
    };
    let mut args = strings(&[
        "--sdk", sdk_name, "swiftc", "-sdk", &sdk, "-target", &triple,
    ]);
    args.extend(packages.attach_installed(&ctx, &dir)?);
    for name in FILES
        .iter()
        .filter(|file| file.ends_with(".a") || file.ends_with(".o"))
    {
        args.push(dir.join(name).display().to_string());
    }
    args.extend(strings(SWIFT_FRAMEWORKS));
    args.extend(strings(&[
        "-liconv",
        "-Xlinker",
        "-dead_strip",
        "-Xlinker",
        "-unexported_symbol",
        "-Xlinker",
        "_exact_links_create_deferred",
    ]));
    if simulator {
        args.extend(strings(&["-Xlinker", "-objc_stubs_small"]));
    }
    let entitlements = swift_link::entitle_simulator_app_modules(
        &mut args,
        bundle,
        &plist.bundle_id,
        simulator,
        &packages,
        false,
    )?;
    args.extend([
        "-o".into(),
        bundle.join(&plist.executable_name).display().to_string(),
    ]);
    run_in(app, "xcrun", &args)?;
    entitlements.remove()?;
    if !simulator {
        compile_icon(manifest, app, &ctx, plist)?;
    }
    fs::remove_dir_all(&work).map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn compile_icon(
    manifest: &contract::Manifest,
    app: &Path,
    build: &native_views::local::Build<'_>,
    plist: &mut exact_apple_stamp::plist::PlistOptions,
) -> Result<()> {
    // Only an explicitly declared full-size PNG is an input to the asset
    // compiler. Smaller development icons keep the portable plist path.
    let Some(src) = manifest.json["icons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|icon| icon["sizes"] == "1024x1024")
        .filter_map(|icon| icon["src"].as_str())
        .find(|s| s.to_ascii_lowercase().ends_with(".png"))
    else {
        return Ok(());
    };
    let source = join_confined(app, Path::new(src)).map_err(|e| e.to_string())?;
    let staging = tempfile::tempdir_in(build.out).map_err(|e| e.to_string())?;
    let catalog = staging.path().join("Assets.xcassets");
    let icons = catalog.join("AppIcon.appiconset");
    fs::create_dir_all(&icons).map_err(|e| e.to_string())?;
    let png = read_no_follow(&source).map_err(|e| e.to_string())?;
    fs::write(icons.join("Icon.png"), png).map_err(|e| e.to_string())?;
    let metadata = serde_json::json!({
        "images":[{"filename":"Icon.png","idiom":"universal","platform":"ios","size":"1024x1024"}],
        "info":{"author":"xcode","version":1}
    });
    fs::write(icons.join("Contents.json"), metadata.to_string()).map_err(|e| e.to_string())?;
    let compiled = staging.path().join("compiled");
    fs::create_dir(&compiled).map_err(|e| e.to_string())?;
    let mut args = icon_args(build.sdk_name, &plist.minimum_os, &plist.device_family);
    args.extend(strings(&[
        &catalog.display().to_string(),
        "--compile",
        &compiled.display().to_string(),
        "--output-partial-info-plist",
        &staging.path().join("icons.plist").display().to_string(),
    ]));
    run_in(app, "xcrun", &args)?;
    if !compiled.join("Assets.car").is_file() {
        return Err("asset compiler did not produce an app icon catalogue".into());
    }
    for file in fs::read_dir(compiled).map_err(|e| e.to_string())? {
        let file = file.map_err(|e| e.to_string())?;
        let dest = build.resources.join(file.file_name());
        if dest.exists() {
            return Err(format!("app icon would replace {}", dest.display()).into());
        }
        fs::rename(file.path(), dest).map_err(|e| e.to_string())?;
    }
    plist.asset_icon = Some("AppIcon".into());
    Ok(())
}

fn icon_args(sdk_name: &str, minimum_os: &str, families: &[u8]) -> Vec<String> {
    let mut args = strings(&[
        "actool",
        "--compress-pngs",
        "--platform",
        sdk_name,
        "--minimum-deployment-target",
        minimum_os,
        "--app-icon",
        "AppIcon",
    ]);
    for family in families {
        args.extend(strings(&[
            "--target-device",
            if *family == 2 { "ipad" } else { "iphone" },
        ]));
    }
    args
}

/// Keep the .app and the AppDrop payload from the same staged publication.
pub fn archive(bundle: &Path, output: &Path) -> std::result::Result<(), StampError> {
    let folder = bundle
        .parent()
        .ok_or_else(|| StampError::new("stamp.archive", "missing staging directory"))?;
    let payload = folder.join("Payload");
    let staged = payload.join(bundle.file_name().unwrap());
    let io = |e: std::io::Error| StampError::new("stamp.archive", e.to_string());
    fs::create_dir(&payload).map_err(io)?;
    fs::rename(bundle, &staged).map_err(io)?;
    run_in(
        folder,
        "/usr/bin/ditto",
        &strings(&[
            "-c",
            "-k",
            "--norsrc",
            "--keepParent",
            "Payload",
            &output.display().to_string(),
        ]),
    )
    .map_err(|e| StampError::new("stamp.archive", e.to_string()))?;
    fs::rename(&staged, bundle).map_err(io)?;
    fs::remove_dir(payload).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compress_standalone_icons_for_both_device_families() {
        let args = icon_args("iphoneos", "17.0", &[1, 2]);
        assert!(args.iter().any(|arg| arg == "--compress-pngs"));
        for device in ["iphone", "ipad"] {
            assert!(args
                .windows(2)
                .any(|pair| pair == ["--target-device", device]));
        }
    }

    #[test]
    fn the_installed_kit_binds_sdk_target_revision_and_each_input() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("apple/modules");
        fs::create_dir_all(&dir).unwrap();
        let host = HostPackManifest::default_for(SdkTarget::Device);
        for file in FILES {
            fs::write(dir.join(file), file).unwrap();
        }
        let verify = |manifest| checked_dir(temp.path(), manifest);
        assert!(verify(&host).is_err());
        let index = Index::read(&dir, &host).unwrap();
        fs::write(dir.join("index.json"), serde_json::to_vec(&index).unwrap()).unwrap();
        assert_eq!(verify(&host).unwrap(), dir);
        let mut other = host.clone();
        other.commit = "other".into();
        assert!(verify(&other).is_err());
        let simulator = HostPackManifest::default_for(SdkTarget::Simulator);
        assert!(verify(&simulator).is_err());
        for name in FILES {
            fs::write(dir.join(name), "changed").unwrap();
            assert!(verify(&host).is_err());
            fs::write(dir.join(name), name).unwrap();
        }
        fs::write(dir.join("LocalPrevious.swiftmodule"), "stale").unwrap();
        assert!(verify(&host).is_err());
    }
}
