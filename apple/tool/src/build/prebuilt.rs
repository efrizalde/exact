//! One simulator resident executable; app inputs are stamped after the cache lookup.
use super::*;
use exact_session_host::{BuildInput, BuildPublication, BuildRecord, BuildStatus, BuildStep};
use publication::{Output, Publication};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::time::Instant;

include!("../../../link_table.rs");

/// Every row, reading accessibility through scene receipts; a host that may open a list
/// (`lists`) pairs its rows, and one that cannot links no list row.
pub(super) fn links(lists: bool) -> (String, String) {
    macro_rules! emit {
        ($($name:ident => $field:ident [$catalogue:ident $($selection:tt)*]),*) => {{
            let mut header = "void *exact_links_create(void);\nvoid *exact_links_create_deferred(void);\n".to_string();
            let mut swift = "import UIKit\nfunc appLinks(_ openAtCreation: Bool = true) -> UnsafeMutableRawPointer {\n let links = (openAtCreation ? exact_links_create() : exact_links_create_deferred())!\n".to_string();
            crate::selection::link_border_grid(&mut header, &mut swift);
            $(if lists || !matches!(stringify!($name), "lists" | "list_seek") {
                header += concat!("void exact_links_", stringify!($name), "(void *);\n");
                swift += concat!(" exact_links_", stringify!($name), "(links)\n");
            })*
            let publisher = if lists { "row_pairs" } else { "receipts" };
            header += &format!("void exact_links_accessibility_{publisher}(void *);\n");
            swift += &format!(" exact_links_accessibility_{publisher}(links)\n");
            swift += " return links\n}\n";
            (header, swift)
        }};
    }
    apple_links!(emit)
}

/// The registry source and whether it links the router. A resident host opens plans it has
/// not seen, so it calls every row; a product calls the rows its plan requires. A Canvas
/// product whose alert can become inert keeps every row, because the dialog host retires an
/// inert alert only where the navigation adapter is compiled; it links the list rows and the
/// row-pair publisher only where its plan has a list (`lists`).
pub(super) fn registry(
    every_row: bool,
    lists: bool,
    bytes: &[u8],
) -> Result<((String, String), bool)> {
    if every_row {
        Ok((links(lists), true))
    } else {
        crate::selection::swift_registry(bytes)
    }
}

#[cfg(test)]
#[test]
fn list_seek_registry_resident_selects_both_rows_in_order() {
    let (header, swift) = links(true);
    assert!(swift.contains("exact_links_border_grid(links,"));
    assert!(header.contains("void exact_links_lists(void *);\nvoid exact_links_list_seek(void *);"));
    assert!(swift.contains(" exact_links_lists(links)\n exact_links_list_seek(links)"));
    assert!(swift.ends_with(" exact_links_accessibility_row_pairs(links)\n return links\n}\n"));
}

#[cfg(test)]
#[test]
fn every_row_registry_without_a_list_links_no_list_row_or_row_pairs() {
    let (header, swift) = links(false);
    for text in [&header, &swift] {
        assert!(!text.contains("exact_links_lists"), "{text}");
        assert!(!text.contains("exact_links_list_seek"), "{text}");
        assert!(!text.contains("row_pairs"), "{text}");
    }
    assert!(swift.contains(" exact_links_router(links)\n"));
    assert!(swift.ends_with(" exact_links_accessibility_receipts(links)\n return links\n}\n"));
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Content, toolchain and SDK identity; app plans and worktree locations are absent.
pub fn key() -> Result<String> {
    key_with(|file| fs::read(file))
}

fn key_with(read: impl Fn(&Path) -> std::io::Result<Vec<u8>>) -> Result<String> {
    Ok(Recipe::new(ResidentKind::Core).key(read)?.key)
}

const SDK: &str = "iphonesimulator";
pub(super) const TRIPLE: &str = "arm64-apple-ios16.0-simulator";
const ARCHIVE: &str = "libexact_apple_development.a";
const LINK: &str = "resident link";

pub(super) fn authored_inert(plan: &exact_plan::Plan) -> bool {
    plan.bindings.iter().any(|binding| {
        binding.kind == exact_plan::BindingKind::Prop
            && binding.id == exact_schema::PropId::Inert as u16
    })
}

pub(super) fn status_observation(
    simulator: bool,
    app: &str,
    source: &Path,
    sources: &mut Vec<PathBuf>,
    args: &mut Vec<String>,
) {
    if simulator
        && source.starts_with(root().join("target/status-observer"))
        && ["status-", "inert-", "closed-status-"]
            .iter()
            .any(|prefix| app.starts_with(prefix))
    {
        args.extend(strings(&["-D", "STATUS_OBSERVATION"]));
        if app == "inert-release-post-removed" {
            args.extend(strings(&["-D", "STATUS_POST_OMITTED"]));
        }
        sources.extend(
            ["Tree", "InertWitness"]
                .map(|name| root().join(format!("apple/tool/tests/accessibility/{name}.swift"))),
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ResidentKind {
    Core,
    Calls,
    Canvas,
    CanvasCalls,
}

impl ResidentKind {
    pub(super) fn for_plan(bytes: &[u8], draws: bool) -> Result<Self> {
        let calls = !crate::selection::app_sources(bytes)?.is_empty();
        Ok(match (draws, calls) {
            (false, false) => Self::Core,
            (false, true) => Self::Calls,
            (true, false) => Self::Canvas,
            (true, true) => Self::CanvasCalls,
        })
    }

    pub(super) fn draws(self) -> bool {
        matches!(self, Self::Canvas | Self::CanvasCalls)
    }

    pub(super) fn calls(self) -> bool {
        matches!(self, Self::Calls | Self::CanvasCalls)
    }
}

pub(super) struct Recipe {
    kind: ResidentKind,
}

impl Recipe {
    pub(super) fn new(kind: ResidentKind) -> Self {
        Self { kind }
    }

    pub(super) fn archive(&self) -> &'static str {
        match self.kind {
            ResidentKind::Core => "rust-vectors-native",
            ResidentKind::Calls => "rust-app-calls",
            ResidentKind::Canvas => "rust-canvas-draw",
            ResidentKind::CanvasCalls => "rust-canvas-calls",
        }
    }

    fn packages(&self) -> &'static [&'static str] {
        &["exact-apple-development", "exact-apple-tool"]
    }

    fn key(&self, read: impl Fn(&Path) -> std::io::Result<Vec<u8>>) -> Result<Identity> {
        let version = match self.kind {
            ResidentKind::Core => "resident-all-v1",
            ResidentKind::Calls => "resident-app-calls-v1",
            ResidentKind::Canvas => "resident-canvas-draw-v1",
            ResidentKind::CanvasCalls => "resident-canvas-calls-v1",
        };
        input_key(
            &root(),
            self.packages(),
            SDK,
            &format!("{TRIPLE};{version}"),
            read,
        )
    }

    pub(super) fn rust_flags(&self, measure: bool) -> String {
        let selected = if self.kind.draws() {
            ",'--cfg','exact_canvas_draw','--cfg','exact_apple_canvas'"
        } else {
            ",'--cfg','exact_vectors','--cfg','exact_vector_images','--cfg','exact_select_control','--cfg','exact_switch_control','--cfg','exact_key_routes'"
        };
        let calls = if self.kind.calls() {
            ",'--cfg','exact_app_calls'"
        } else {
            ""
        };
        let counts = if measure && self.kind.draws() {
            ",'--cfg','exact_canvas_measure'"
        } else {
            ""
        };
        format!(
            "['--cfg','exact_typography','--cfg','exact_native','--cfg','exact_scene_admission'{selected}{calls}{counts}]"
        )
    }

    pub(super) fn swift_defines(&self) -> impl Iterator<Item = String> + '_ {
        [
            "RESIDENT",
            "SCROLL",
            "ACCESSIBILITY_HIDDEN",
            "REPORTS",
            "IMAGE_REPORTS",
            "CLOCK",
            "HEADING",
            "BUTTON",
            "FIELD",
            "APPEARANCE",
            "BOX_PAINT",
            "TEXT_STYLES",
            "TYPOGRAPHY",
            "NATIVE_HINTS",
            "ALERTS",
            "VISUAL_STYLE",
            "SNAP",
            "NAV_CHROME",
            "HREFS",
            "VIEWPORT",
            "DOCUMENT_HEAD",
            "LANDMARKS",
            "STATUS_ANNOUNCEMENTS",
            "AUTHORED_INERT",
            "COLOUR_SCOPES",
            "IMAGES",
            "IMAGE_CONTROL_HIT",
            "VECTORS",
            "ACCESSIBILITY",
            "TEST_IDENTIFIERS",
            "ACCEPTANCE",
            "NAVIGATION",
            "ROUTED_PAINT",
            "DEVELOPMENT",
        ]
        .into_iter()
        .filter(|flag| {
            !self.kind.draws()
                || !matches!(
                    *flag,
                    "ACCESSIBILITY_HIDDEN"
                        | "STATUS_ANNOUNCEMENTS"
                        | "AUTHORED_INERT"
                        | "IMAGE_REPORTS"
                        | "IMAGES"
                        | "IMAGE_CONTROL_HIT"
                        | "VECTORS"
                        | "ACCEPTANCE"
                )
        })
        .chain((self.kind.calls()).then_some("APP_CALLS"))
        .chain(
            (self.kind.draws())
                .then_some("CANVAS CANVAS_DEVELOPMENT")
                .into_iter()
                .flat_map(str::split_whitespace),
        )
        .flat_map(|flag| strings(&["-D", flag]))
    }

    pub(super) fn ordinary_swift_flags(&self) -> impl Iterator<Item = String> + '_ {
        strings(SWIFT_IMAGES)
            .into_iter()
            .chain(strings(SWIFT_VECTORS))
            .chain(strings(SWIFT_NATIVE_HINTS))
            .chain(strings(SWIFT_SCENE_ADMISSION))
            .chain(strings(&["-D", "FIELD_CHANGE"]))
            .chain(self.swift_defines())
            .chain(strings(&[
                "-D",
                "FIELD_POLICY",
                "-D",
                "FIELD_INPUT",
                "-D",
                "FIELD_KEYS",
                "-D",
                "HOVER",
                "-D",
                "CAPTURED_SESSION",
                "-D",
                "CAPTURED_CLOCK",
                "-D",
                "CAPTURED_SHOWN",
                "-D",
                "DIALOG_COMMANDS",
                "-D",
                "BACK_GUARDS",
            ]))
    }

    fn selection(&self, sdk: String, swift: String) -> BTreeMap<String, String> {
        BTreeMap::from([
            ("catalogue".into(), self.archive().into()),
            ("deployment target".into(), TRIPLE.into()),
            ("mode".into(), "development".into()),
            ("sdk".into(), sdk),
            ("rust flag selection".into(), self.rust_flags(true)),
            (
                "rust features".into(),
                if self.kind.calls() {
                    "app-calls"
                } else {
                    "default"
                }
                .into(),
            ),
            ("swift flag selection".into(), swift),
        ])
    }
}

pub(super) fn swift_flag_selection(args: &[String]) -> String {
    std::iter::once(SWIFT_OPTIMIZATION)
        .chain(
            args.windows(2)
                .filter(|pair| matches!(pair[0].as_str(), "-D" | "-Xcc" | "-framework"))
                .flat_map(|pair| pair.iter().map(String::as_str)),
        )
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) struct Identity {
    pub(super) key: String,
    sdk: String,
}

pub(super) fn input_key(
    workspace: &Path,
    names: &[&str],
    sdk_name: &str,
    recipe: &str,
    read: impl Fn(&Path) -> std::io::Result<Vec<u8>>,
) -> Result<Identity> {
    let manifest = workspace.join("Cargo.toml");
    let metadata: serde_json::Value = serde_json::from_str(&run(
        "cargo",
        &strings(&[
            "metadata",
            "--locked",
            "--offline",
            "--format-version",
            "1",
            "--manifest-path",
            manifest
                .to_str()
                .ok_or("Cargo manifest path is not UTF-8")?,
        ]),
    )?)
    .map_err(|e| e.to_string())?;
    let packages = metadata["packages"]
        .as_array()
        .ok_or("cargo metadata lacks packages")?;
    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or("cargo metadata lacks resolved dependencies")?;
    let workspace_members = metadata["workspace_members"]
        .as_array()
        .ok_or("cargo metadata lacks workspace members")?
        .iter()
        .map(|id| {
            id.as_str()
                .ok_or("cargo metadata has an invalid workspace member")
        })
        .collect::<std::result::Result<BTreeSet<_>, _>>()?;
    let mut pending = names
        .iter()
        .map(|name| {
            packages
                .iter()
                .find(|p| p["name"] == *name && p["source"].is_null())
                .and_then(|p| p["id"].as_str())
                .ok_or_else(|| format!("missing workspace package {name}"))
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut selected = BTreeSet::new();
    let mut roots = BTreeSet::new();
    let mut membership = BTreeMap::new();
    while let Some(id) = pending.pop() {
        if !selected.insert(id) {
            continue;
        }
        let package = packages
            .iter()
            .find(|p| p["id"] == id)
            .ok_or("resolved package is missing")?;
        let identity = if package["source"].is_null() {
            let manifest = Path::new(
                package["manifest_path"]
                    .as_str()
                    .ok_or("package lacks manifest")?,
            );
            let relative = manifest
                .strip_prefix(workspace)
                .map_err(|e| e.to_string())?;
            roots.insert(relative.parent().ok_or("manifest lacks directory")?);
            (0, relative.as_os_str().as_encoded_bytes())
        } else {
            (1, id.as_bytes())
        };
        membership.insert(identity, workspace_members.contains(id));
        let node = nodes
            .iter()
            .find(|n| n["id"] == id)
            .ok_or("resolved dependency node is missing")?;
        for dependency in node["deps"]
            .as_array()
            .ok_or("resolved dependency list is missing")?
        {
            let kinds = dependency["dep_kinds"]
                .as_array()
                .ok_or("resolved dependency lacks kind")?;
            if kinds
                .iter()
                .any(|kind| kind["kind"].as_str() != Some("dev"))
            {
                pending.push(
                    dependency["pkg"]
                        .as_str()
                        .ok_or("resolved dependency lacks package id")?,
                );
            }
        }
    }
    let mut args = strings(&[
        "-C",
        workspace
            .to_str()
            .ok_or("Cargo workspace path is not UTF-8")?,
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
    ]);
    args.extend(roots.iter().map(|p| p.display().to_string()));
    args.extend(strings(&[
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "toolchain/device/release.toml",
        catalogue::REMAP_WRAPPER,
    ]));
    let mut hash = Sha256::new();
    hash.update((membership.len() as u64).to_le_bytes());
    for ((origin, id), member) in membership {
        hash.update([origin, u8::from(member)]);
        hash.update((id.len() as u64).to_le_bytes());
        hash.update(id);
    }
    let files = run("git", &args)?;
    hash_files(&mut hash, workspace, &files, &read)?;
    let env: BTreeMap<std::ffi::OsString, std::ffi::OsString> = std::env::vars_os().collect();
    let cargo_home = cargo_home(workspace, &env);
    hash_build_inputs(&mut hash, workspace, &env, cargo_home.as_deref(), &read)?;
    let sdk = sdk_tool("xcrun", &strings(&["--sdk", sdk_name, "--show-sdk-path"]))?;
    for identity in [
        run("cargo", &strings(&["-V"]))?,
        run("rustc", &strings(&["-vV"]))?,
        run_swift(
            &strings(&["--sdk", sdk_name, "swiftc", "--version"]),
            &workspace.join("target/skelios"),
        )?,
        sdk.clone(),
        fs::read_to_string(Path::new(&sdk).join("SDKSettings.json")).map_err(|e| e.to_string())?,
        recipe.into(),
    ] {
        hash.update((identity.len() as u64).to_le_bytes());
        hash.update(identity.as_bytes());
    }
    Ok(Identity {
        key: format!("{:x}", hash.finalize()),
        sdk: Path::new(&sdk)
            .file_name()
            .ok_or("SDK path has no name; repair the selected Xcode SDK")?
            .to_string_lossy()
            .into_owned(),
    })
}

fn cargo_home(
    workspace: &Path,
    env: &BTreeMap<std::ffi::OsString, std::ffi::OsString>,
) -> Option<PathBuf> {
    env.get(std::ffi::OsStr::new("CARGO_HOME"))
        .map(PathBuf::from)
        .or_else(|| {
            env.get(std::ffi::OsStr::new("HOME"))
                .map(|path| PathBuf::from(path).join(".cargo"))
        })
        .map(|path| workspace.join(path))
}

fn prebuilt_build_environment(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    catalogue::declared_build_environment(name)
        || ([
            "CARGO_PROFILE_",
            "CARGO_TARGET_",
            "CARGO_BUILD_",
            "CARGO_CFG_",
            "CARGO_FEATURE_",
            "RUSTC_",
            "RUSTFLAGS",
            "RUSTDOCFLAGS",
            "SOURCE_DATE_EPOCH",
            "CARGO_ENCODED_RUSTFLAGS",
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
        || matches!(name, "RUSTC" | "CC" | "AR" | "CXX" | "CARGO_INCREMENTAL")
}

fn hash_framed(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

fn hash_build_inputs(
    hash: &mut Sha256,
    workspace: &Path,
    env: &BTreeMap<std::ffi::OsString, std::ffi::OsString>,
    cargo_home: Option<&Path>,
    read: impl Fn(&Path) -> std::io::Result<Vec<u8>>,
) -> Result<()> {
    hash_framed(hash, b"prebuilt-env-v1");
    for (name, value) in env {
        if prebuilt_build_environment(name) {
            hash_framed(hash, name.as_encoded_bytes());
            hash_framed(hash, value.as_encoded_bytes());
        }
    }
    hash_framed(hash, b"prebuilt-cargo-config-v1");
    let directories = workspace
        .ancestors()
        .enumerate()
        .map(|(depth, path)| (Some(depth), path.join(".cargo")))
        .filter(|(_, path)| cargo_home != Some(path.as_path()));
    for (depth, directory) in directories.chain(cargo_home.map(|path| (None, path.to_path_buf()))) {
        for file in ["config", "config.toml"] {
            match read(&directory.join(file)) {
                Ok(bytes) => {
                    match depth {
                        Some(depth) => hash_framed(hash, &(depth as u64).to_le_bytes()),
                        None => hash_framed(hash, b"user"),
                    }
                    hash_framed(hash, file.as_bytes());
                    hash_framed(hash, &bytes);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) => {}
                Err(error) => return Err(format!("read Cargo configuration: {error}").into()),
            }
        }
    }
    Ok(())
}

fn hash_files(
    hash: &mut Sha256,
    workspace: &Path,
    files: &str,
    read: impl Fn(&Path) -> std::io::Result<Vec<u8>>,
) -> Result<()> {
    for file in files.split_terminator('\0').collect::<BTreeSet<_>>() {
        let path = Path::new(file);
        if path
            .components()
            .any(|c| matches!(c.as_os_str().to_str(), Some("benches" | "target")))
            || (path.components().any(|c| c.as_os_str() == "tests")
                && !file.starts_with("apple/tool/tests/accessibility/")
                && file != "apple/tool/tests/images/MixedChecks.swift"
                && file != "apple/transport/tests/bridge.rs")
            || file.ends_with("_tests.rs")
            || file.ends_with(".md")
        {
            continue;
        }
        hash.update((file.len() as u64).to_le_bytes());
        hash.update(file.as_bytes());
        let bytes = read(&workspace.join(path))
            .map_err(|e| format!("host input {file}: {e}; restore the input before rebuilding"))?;
        // The resident build has no input audit, so hash the raw root manifest bytes.
        // The archive audit refuses builds that read the raw manifest.
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn resident_key_includes_raw_root_manifest_and_whole_lockfile() {
    let digest = |manifest: &str, lock: &str| {
        let mut hash = Sha256::new();
        hash_files(
            &mut hash,
            Path::new(""),
            "Cargo.toml\0Cargo.lock\0",
            |file| {
                let text = match file.to_str().unwrap() {
                    "Cargo.toml" => manifest,
                    "Cargo.lock" => lock,
                    _ => panic!("unexpected resident input {file:?}"),
                };
                Ok(text.as_bytes().to_vec())
            },
        )
        .unwrap();
        hash.finalize()
    };
    let baseline = "[workspace]\nmembers=['reached','unrelated']\n";
    let reordered = "[workspace]\nmembers=['unrelated','reached']\n";
    let reached_lock = "version = 4\n[[package]]\nname='reached'\nversion='0.1.0'\n";
    let lock = format!("{reached_lock}[[package]]\nname='unrelated'\nversion='0.1.0'\n");
    assert_ne!(
        digest(baseline, &lock),
        digest(reordered, &lock),
        "reordering members with the lockfile fixed must change the resident key"
    );
    assert_ne!(
        digest(reordered, reached_lock),
        digest(reordered, &lock),
        "adding an unrelated record with the manifest fixed must change the resident key"
    );
}

#[cfg(any(unix, test))]
pub(super) struct Building(pub(super) PathBuf);
#[cfg(any(unix, test))]
impl Drop for Building {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
include!("prebuilt_local.rs");

#[cfg(not(unix))]
pub(super) fn prepare_for(_: ResidentKind, _: impl FnMut(&str) -> Result<()>) -> Result<Prepared> {
    Err(catalogue::requires_mac())
}

/// A cache miss announces compilation; a hit never enters the compilation stage.
pub fn prepare(stage: impl FnMut(&str) -> Result<()>) -> Result<PathBuf> {
    Ok(prepare_for(ResidentKind::Core, stage)?.host)
}

pub(super) struct Prepared {
    pub(super) host: PathBuf,
    key: String,
    selection: BTreeMap<String, String>,
    steps: [BuildStep; 2],
}

fn step(
    name: &str,
    status: BuildStatus,
    reason: impl Into<String>,
    elapsed_ms: Option<u64>,
) -> BuildStep {
    BuildStep {
        name: name.into(),
        status,
        inputs: vec![],
        reason: Some(reason.into()),
        elapsed_ms,
    }
}

pub(super) fn stamp(session: &str, out: &Path, source: &Path) -> Result<Publication> {
    let data_app = source.parent().ok_or("app source needs a directory")?;
    stamp_with(
        session,
        || Output::claim(out),
        source,
        data_app,
        |_| Ok(()),
        None,
        None,
    )
}
pub(super) fn stamp_with<'a>(
    session: &str,
    output: impl FnOnce() -> Result<Output<'a>>,
    source: &Path,
    data_app: &Path,
    stage: impl FnMut(&str) -> Result<()>,
    previous: Option<&Publication>,
    input: Option<BuildInput>,
) -> Result<Publication> {
    stamp_with_session(
        None, session, output, source, data_app, stage, previous, input,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn stamp_with_session<'a>(
    compile_session: Option<&mut contract::CompileSession>,
    session: &str,
    output: impl FnOnce() -> Result<Output<'a>>,
    source: &Path,
    data_app: &Path,
    mut stage: impl FnMut(&str) -> Result<()>,
    previous: Option<&Publication>,
    input: Option<BuildInput>,
) -> Result<Publication> {
    let app = source.parent().ok_or("app source needs a directory")?;
    if previous.is_none() {
        resident::Resident::check(session, app)?;
    }
    let manifest = contract::Manifest::read(app)?;
    if previous.is_some_and(|publication| publication.manifest().declared) && !manifest.declared {
        return Err(
            "captured app.json is missing; restore it or close and reopen the iOS host".into(),
        );
    }
    let plan_started = Instant::now();
    let (plan, map) = origin::compile_in(
        compile_session,
        source,
        origin::Target::Resident,
        |errors| {
            Failure::Admission(
                errors
                    .into_iter()
                    .map(|error| {
                        crate::failure::check_failed(error.to_string(), &["exact", "build", "ios"])
                    })
                    .collect(),
            )
        },
    )?;
    if previous.is_some() {
        resident::Resident::check(session, app)?;
    }
    let haptics = haptics::Patterns::for_plan(app, &manifest.json, &plan)?;
    let (surfaces, vector_data) = resident::admit(&plan, &map, app, data_app, None)?;
    let output = output()?;
    let drawers = surfaces.drawers;
    let bytes = plan.encode();
    let kind = ResidentKind::for_plan(&bytes, !drawers.is_empty())?;
    let mut plan_step = step(
        "hello.plan",
        BuildStatus::Rebuilt,
        if input.is_some() {
            "compiled the edited app input"
        } else {
            "compiled the app publication"
        },
        Some(plan_started.elapsed().as_millis() as u64),
    );
    plan_step.inputs.extend(input);
    let prepared = if kind.draws() {
        stage("compile")?;
        let host = output.path.join("canvas-host");
        fs::create_dir_all(&host).map_err(|error| error.to_string())?;
        let options = Options {
            simulator: true,
            development: true,
            reference: false,
        };
        let canvas_archive_started = Instant::now();
        let canvas = super::canvas::prepare(
            data_app,
            &host,
            options,
            drawers.clone(),
            super::canvas::Host::Resident(kind),
            surfaces.has_undrawn,
            &plan,
        )?;
        let canvas_archive_ms = canvas_archive_started.elapsed().as_millis() as u64;
        let canvas_link_started = Instant::now();
        let mut swift_selection = String::new();
        app_product_at(
            options,
            ("host", &root().join("apple/development/app.contract")),
            false,
            false,
            Some(("host", &host, kind)),
            BuildAction::RecordSwift {
                selection: &mut swift_selection,
                archive: None,
            },
            Some(&canvas),
        )?;
        let canvas_link_ms = canvas_link_started.elapsed().as_millis() as u64;
        let recipe = Recipe::new(kind);
        let identity = recipe.key(|path| fs::read(path))?;
        let key =
            digest(&fs::read(host.join("Hello.app/Hello")).map_err(|error| error.to_string())?);
        let mut selection = recipe.selection(identity.sdk, swift_selection);
        selection.extend([
            ("rust flag selection".into(), canvas.rust_flags),
            ("rust features".into(), canvas.rust_features),
        ]);
        Prepared {
            host,
            key,
            selection,
            steps: [
                step(
                    ARCHIVE,
                    BuildStatus::Rebuilt,
                    "linked the selected data crate and Canvas 2D adapter",
                    Some(canvas_archive_ms),
                ),
                step(
                    LINK,
                    BuildStatus::Rebuilt,
                    "linked the app-specific Canvas 2D host",
                    Some(canvas_link_ms),
                ),
            ],
        }
    } else {
        prepare_for(kind, &mut stage)?
    };
    let mut steps = Vec::with_capacity(5);
    steps.push(plan_step);
    steps.extend(prepared.steps);
    stage("bundle assembly")?;
    let assembly_started = Instant::now();
    let out = output.path;
    let bundle = out.join("Hello.app");
    if bundle.exists() {
        fs::remove_dir_all(&bundle).map_err(|e| e.to_string())?;
    }
    resident::copy(&prepared.host.join("Hello.app"), &bundle)?;
    haptics.stage(&bundle)?;
    fs::copy(prepared.host.join("link.map"), out.join("link.map")).map_err(|e| e.to_string())?;
    let identifier = format!("org.exact.skeleton.{}.development.{session}", manifest.id);
    if !exact_apple_stamp::plist::background_tasks_from_manifest(&identifier, &manifest)
        .map_err(|e| e.to_string())?
        .is_empty()
    {
        return Err("background_tasks require a linked iOS app with pre-scene launch registration; build a standalone iOS app instead".into());
    }
    let app_fonts = exact_apple_stamp::plist::collect_bundled_fonts(app, &plan);
    let opts = publication::plist_options(
        &identifier,
        &manifest.name,
        true,
        false,
        publication::supports_multiple_scenes(&plan),
        app_fonts,
        &manifest,
    )?
    .with_protocol_routes(exact_module_schema::local::protocol_routes(app)?);
    let plist = exact_apple_stamp::plist::render_info_plist(&opts);
    fs::write(bundle.join("Info.plist"), &plist).map_err(|e| e.to_string())?;
    fs::write(bundle.join("hello.plan"), &bytes).map_err(|e| e.to_string())?;
    let stacks_file = bundle.join("font-stacks.json");
    if stacks_file.exists() {
        let _ = fs::remove_file(&stacks_file);
    }
    if let Some(stacks_json) = exact_apple_stamp::plist::serialize_custom_font_stacks(&plan) {
        fs::write(&stacks_file, stacks_json).map_err(|e| e.to_string())?;
    }
    if kind.draws() {
        fs::write(
            bundle.join("canvas-drawers.json"),
            serde_json::to_vec(&drawers).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    fs::write(bundle.join("vectors.bin"), vector_data).map_err(|e| e.to_string())?;
    let sites = map.development_table(&bytes, app)?;
    // XST carries the plan digest in its header.
    let key = format!(
        "{:x}",
        sha2::digest::Output::<Sha256>::from_slice(&sites[4..36])
    );
    fs::write(bundle.join("hello.sites"), sites).map_err(|e| e.to_string())?;
    fs::write(
        bundle.join("hello.selections"),
        map.selection_table(&bytes, app)?,
    )
    .map_err(|e| e.to_string())?;
    if app.join("assets").is_dir() {
        resident::copy(&app.join("assets"), &bundle.join("assets"))?;
    }
    steps.push(step(
        "bundle assembly",
        BuildStatus::Rebuilt,
        "stamped the app into the resident bundle",
        Some(assembly_started.elapsed().as_millis() as u64),
    ));
    let signing_started = Instant::now();
    run(
        "/usr/bin/codesign",
        &[
            "--force".into(),
            "--sign".into(),
            "-".into(),
            bundle.display().to_string(),
        ],
    )?;
    steps.push(step(
        "signing",
        BuildStatus::Rebuilt,
        "signed the assembled bundle ad hoc",
        Some(signing_started.elapsed().as_millis() as u64),
    ));
    let executable = bundle.join("Hello");
    let executable_bytes = fs::metadata(&executable).map_err(|e| e.to_string())?.len();
    let ledger = ledger::of_bundle(&out.join("link.map"), &bundle, &executable)?;
    let bundle_bytes = directory_bytes(&bundle)?;
    let product = Product {
        bundle,
        executable,
        identifier,
        executable_bytes,
        bundle_bytes,
        ledger,
    };
    fs::write(
        out.join("product.json"),
        serde_json::to_vec_pretty(&product).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let record = BuildRecord {
        target: "ios/publication".into(),
        key,
        previous_key: previous.map(|publication| publication.build().key.clone()),
        steps,
        publication: Some(BuildPublication {
            selection: prepared.selection,
            cache_key: prepared.key,
            executable_bytes,
            bundle_bytes,
            open_reused: None,
            reinstalled: false,
            plan_replaced_in_place: None,
            live_plan_revision: None,
        }),
    };
    Ok(Publication::new(
        product, record, output, data_app, manifest,
    ))
}

/// Compile the clock for the selected SDK. The caller chooses which link step consumes it.
pub fn compile_clock_object(
    sdk_name: &str,
    triple: &str,
    sdk: &str,
    out: &Path,
    reuse: bool,
) -> Result<PathBuf> {
    let mut clock = strings(&[
        "--sdk",
        sdk_name,
        "clang",
        "-target",
        triple,
        "-isysroot",
        sdk,
        if sdk_name == "macosx" { "-O2" } else { "-Oz" },
        "-c",
    ]);
    clock.extend([
        root().join("apple/swift/Clock.c").display().to_string(),
        "-I".into(),
        root().join("apple/include").display().to_string(),
    ]);
    if reuse {
        return super::native_views::reuse::clock_object(out, &clock);
    }
    let object = out.join("Clock.o");
    clock.extend(["-o".into(), object.display().to_string()]);
    run("xcrun", &clock)?;
    Ok(object)
}

#[cfg(test)]
#[path = "prebuilt_tests.rs"]
mod tests;
