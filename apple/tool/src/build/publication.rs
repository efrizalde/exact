//! The signed product and the decisions returned by its build.
use super::*;
use exact_session_host::{BuildInput, BuildRecord};

pub(super) fn check_extensions(manifest: &serde_json::Value) -> Result<()> {
    let (key, kind) = if manifest.pointer("/widgets/0").is_some() {
        ("widgets", "WidgetKit")
    } else if manifest.get("share_target").is_some() {
        ("share_target", "share")
    } else {
        return Ok(());
    };
    Err(Failure::check(format!(
        "The iOS builder cannot package a {kind} extension (.appex). \
         Remove `{key}` from app.json to build the app alone."
    )))
}

/// Apply the opt-in before linking because the Simulator reads its Keychain
/// group from the executable even when the bundle has an ad hoc signature.
pub(super) fn manifest_id(
    action: &BuildAction<'_>,
    manifest: &contract::Manifest,
) -> Result<Option<String>> {
    if !matches!(action, BuildAction::LinkSimulatorApp) {
        return Ok(None);
    }
    if !manifest.json["app"]["id"].is_string() {
        return Err("--manifest-id requires an explicit app.id in app.json".into());
    }
    let id = &manifest.id;
    exact_apple_stamp::plist::validate_bundle_id(id).map_err(|error| error.to_string())?;
    if id.contains('_') {
        return Err("use only letters, digits, periods and hyphens in app.id for Simulator".into());
    }
    Ok(Some(id.clone()))
}

pub(super) fn identifier(
    manifest_id: Option<String>,
    (app, engine, flavor): (&str, &str, &str),
    session: Option<&str>,
    probe: Option<&str>,
) -> String {
    if let Some(id) = manifest_id {
        return id;
    }
    let mut id = format!("org.exact.skeleton.{app}{engine}.{flavor}");
    if let Some(session) = session {
        id.push_str(&format!(".{session}"));
    }
    if let Some(probe) = probe {
        id.push_str(&format!(".probe.{probe}"));
    }
    id
}

pub(super) fn add_launch_sources(
    sources: &mut Vec<PathBuf>,
    out: &Path,
    options: Options,
    launch_marks: bool,
    audit_launch: Option<&Path>,
) -> Result<()> {
    if options.reference {
        let hooks = swift_hooks::launch_hooks(false, false, false, false, options.simulator)
            .replace(swift_hooks::OPEN_APP_SESSION, "");
        fs::write(out.join("Links.swift"), hooks).map_err(|e| e.to_string())?;
        sources.push(out.join("Links.swift"));
    }
    if launch_marks {
        sources.push(root().join("apple/development/LaunchObservation.swift"));
    }
    if let Some(audit) = audit_launch {
        if !options.simulator || !launch_marks {
            return Err(
                "a launch audit requires a simulator development app with transport".into(),
            );
        }
        sources.push(audit.to_path_buf());
    }
    Ok(())
}

#[doc(hidden)]
pub fn build_app_with_launch_audit(
    options: Options,
    app: &str,
    source: &Path,
    audit: &Path,
) -> Result<Product> {
    options.link_standalone(app, source, BuildAction::LinkWithLaunchAudit(audit))
}

#[derive(Serialize)]
#[serde(transparent)]
pub struct Publication {
    product: Product,
    #[serde(skip)]
    build: BuildRecord,
    #[serde(skip)]
    data_app: PathBuf,
    #[serde(skip)]
    _output: fs::File,
    #[serde(skip)]
    manifest: contract::Manifest,
}

pub(super) struct Output<'a> {
    pub(super) path: &'a Path,
    lock: fs::File,
}

impl<'a> Output<'a> {
    pub(super) fn claim(path: &'a Path) -> Result<Self> {
        fs::create_dir_all(path).map_err(|e| e.to_string())?;
        let lock = fs::File::open(path).map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|e| {
            format!("resident output {} is unavailable: {e}; wait for its owning session or use another output directory", path.display())
        })?;
        Ok(Self { path, lock })
    }
}

impl std::ops::Deref for Publication {
    type Target = Product;

    fn deref(&self) -> &Product {
        &self.product
    }
}

impl Publication {
    pub(super) fn new(
        product: Product,
        build: BuildRecord,
        output: Output<'_>,
        data_app: &Path,
        manifest: contract::Manifest,
    ) -> Self {
        Self {
            product,
            build,
            data_app: data_app.to_path_buf(),
            _output: output.lock,
            manifest,
        }
    }

    pub fn build(&self) -> &BuildRecord {
        &self.build
    }

    pub fn manifest(&self) -> &contract::Manifest {
        &self.manifest
    }

    pub fn replace(
        &self,
        session: &str,
        out: &Path,
        source: &Path,
        input: Option<BuildInput>,
    ) -> Result<Self> {
        self.replace_in(None, session, out, source, input)
    }

    pub fn replace_in(
        &self,
        compile_session: Option<&mut contract::CompileSession>,
        session: &str,
        out: &Path,
        source: &Path,
        input: Option<BuildInput>,
    ) -> Result<Self> {
        prebuilt::stamp_with_session(
            compile_session,
            session,
            || Output::claim(out),
            source,
            &self.data_app,
            |_| Ok(()),
            Some(self),
            input,
        )
    }
}

/// Whether `plan` uses multi-window routing (`route_windows`, `openWindow`, `link window=`,
/// or `target="_blank"`), gating `UIApplicationSupportsMultipleScenes` (`LLP 1212.003` D2, `P9`).
pub(super) fn supports_multiple_scenes(plan: &exact_plan::Plan) -> bool {
    if !plan.route_windows.is_empty() {
        return true;
    }
    if plan.router.is_some()
        && (0..plan.strings.len()).any(|i| plan.str(exact_plan::StrId(i as u32)) == "openWindow")
    {
        return true;
    }
    let target_prop = exact_schema::PropId::Target as u16;
    plan.bindings
        .iter()
        .any(|b| b.kind == exact_plan::BindingKind::Prop && b.id == target_prop)
}

#[cfg(test)]
pub(super) fn plist(identifier: &str, images: bool) -> String {
    plist_for_world(identifier, images, false)
}
#[cfg(test)]
pub(super) fn plist_for_world(identifier: &str, images: bool, high_refresh: bool) -> String {
    plist_with_network(identifier, "Hello", images, high_refresh, false)
}
/// Derive a per-app RFC-3986 URL scheme from its bundle identifier so multiple
/// installed `exact3` iOS apps do not collide on the global `exact3://` scheme
/// when opened by external launchers.
pub(super) fn app_url_scheme(identifier: &str) -> String {
    let stripped = identifier
        .strip_prefix("org.exact.skeleton.")
        .or_else(|| identifier.strip_prefix("org.exact3."))
        .or_else(|| identifier.strip_prefix("org.exact."))
        .unwrap_or(identifier);
    let mut scheme = String::from("exact3-");
    let mut last_dash = true;
    for b in stripped.bytes() {
        if b.is_ascii_alphanumeric() {
            scheme.push(b.to_ascii_lowercase() as char);
            last_dash = false;
        } else if !last_dash {
            scheme.push('-');
            last_dash = true;
        }
    }
    while scheme.ends_with('-') {
        scheme.pop();
    }
    if scheme == "exact3" {
        "exact3-app".to_owned()
    } else {
        scheme
    }
}

#[cfg(test)]
pub(super) fn plist_with_network(
    identifier: &str,
    name: &str,
    images: bool,
    high_refresh: bool,
    multiple_scenes: bool,
) -> String {
    let opts = plist_options(
        identifier,
        name,
        images,
        high_refresh,
        multiple_scenes,
        Vec::new(),
        &contract::Manifest::default(),
    )
    .unwrap();
    exact_apple_stamp::plist::render_info_plist(&opts)
}

#[derive(Clone)]
pub(super) struct ProductNames {
    pub product: String,
    pub module: String,
    pub display_name: Option<String>,
}

impl ProductNames {
    /// Derive `PRODUCT_NAME`, NFC Unicode XID Swift module name, and optional
    /// `CFBundleDisplayName` for a linked Apple app. App-independent shared hosts
    /// (resident, `dev-device`, module-host, and reference builds) keep `"Hello"` and
    /// `"ExactHello"`.
    pub(super) fn for_build(manifest: &contract::Manifest, shared_host: bool) -> Result<Self> {
        if shared_host || manifest.name.trim().is_empty() {
            return Ok(Self {
                product: "Hello".into(),
                module: "ExactHello".into(),
                display_name: None,
            });
        }
        let product = exact_apple_stamp::plist::product_name(&manifest.name);
        let name_key = exact_apple_stamp::plist::manifest_name_key(manifest);
        exact_apple_stamp::plist::validate_plist_xml_string(name_key, &product)
            .map_err(crate::Failure::check)?;
        let (display_key, declared) = exact_apple_stamp::plist::manifest_display_entry(manifest);
        exact_apple_stamp::plist::validate_plist_xml_string(display_key, declared)
            .map_err(crate::Failure::check)?;
        let module = exact_apple_stamp::plist::product_module_name(&product);
        let display_name = (declared != product).then(|| declared.to_owned());
        Ok(Self {
            product,
            module,
            display_name,
        })
    }

    pub(super) fn with_resolved_module(&self, mut is_taken: impl FnMut(&str) -> bool) -> Self {
        let mut resolved = self.clone();
        while is_taken(&resolved.module) {
            resolved.module.push_str("App");
        }
        resolved
    }

    pub(super) fn apply(&self, opts: &mut exact_apple_stamp::plist::PlistOptions) {
        opts.bundle_name = self.product.clone();
        opts.executable_name = self.product.clone();
        opts.module_name = self.module.clone();
        opts.display_name = self.display_name.clone();
    }

    pub(super) fn bundle_dir(&self) -> String {
        format!("{}.app", self.product)
    }

    pub(super) fn prepare(
        out: &Path,
        manifest: &contract::Manifest,
        shared_host: bool,
    ) -> Result<(Self, PathBuf, PathBuf)> {
        let names = Self::for_build(manifest, shared_host)?;
        fs::create_dir_all(out).map_err(|e| e.to_string())?;
        let bundle = out.join(names.bundle_dir());
        prepare_bundle(&bundle)?;
        let executable = bundle.join(&names.product);
        Ok((names, bundle, executable))
    }
}

pub(super) fn plist_options(
    identifier: &str,
    name: &str,
    images: bool,
    high_refresh: bool,
    multiple_scenes: bool,
    app_fonts: Vec<String>,
    manifest: &contract::Manifest,
) -> Result<exact_apple_stamp::plist::PlistOptions> {
    let mut opts = exact_apple_stamp::plist::PlistOptions::minimal(identifier, name);
    opts.url_schemes = vec![app_url_scheme(identifier), "exact3".into()];
    opts.allows_local_networking = images;
    opts.high_refresh = high_refresh;
    opts.multiple_scenes = multiple_scenes;
    opts.app_fonts = app_fonts;
    opts.with_app_preferences(manifest)
        .with_url_schemes(manifest)
        .with_open_url_schemes(manifest)
        .with_background_tasks(manifest)
        .map_err(|e| e.to_string().into())
}

pub(super) fn worlds(
    manifest: &serde_json::Value,
) -> Result<std::collections::BTreeMap<String, String>> {
    let mut out = std::collections::BTreeMap::new();
    let Some(raw) = manifest.get("worlds") else {
        return Ok(out);
    };
    let map = raw
        .as_object()
        .ok_or("worlds must be an object mapping canvas surface names to world package names")?;
    for (surface, pkg) in map {
        if surface.trim().is_empty() {
            return Err("worlds surface name must not be empty".into());
        }
        let crate_name = pkg
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("worlds.{surface} must be a non-empty world package name"))?;
        out.insert(surface.clone(), crate_name.to_string());
    }
    Ok(out)
}

pub(super) fn launch_link(manifest: &serde_json::Value) -> Result<bool> {
    let Some(apple) = manifest.get("apple") else {
        return Ok(true);
    };
    let apple = apple
        .as_object()
        .ok_or("apple must be an object; use {\"launchLink\": false} to opt out")?;
    apple.get("launchLink").map_or(Ok(true), |value| {
        value
            .as_bool()
            .ok_or_else(|| "apple.launchLink must be true or false; use false to opt out".into())
    })
}

pub fn outcome(product: &Product) -> Result<Outcome> {
    let mut outcome = Outcome::new(
        serde_json::to_value(product).unwrap(),
        "The Apple bundle is linked.",
    );
    for path in [
        product.executable.clone(),
        product.bundle.join("Info.plist"),
        product.bundle.parent().unwrap().join("link.map"),
    ] {
        outcome.artifacts.push(artifact(&path)?);
    }
    let plan = product.bundle.join("hello.plan");
    if plan.exists() {
        outcome.artifacts.push(artifact(&plan)?);
    }
    Ok(outcome)
}

pub(super) fn record_product(
    out: &Path,
    bundle: PathBuf,
    executable: PathBuf,
    identifier: String,
) -> Result<Product> {
    let executable_bytes = fs::metadata(&executable).map_err(|e| e.to_string())?.len();
    let ledger = ledger::of_bundle(&out.join("link.map"), &bundle, &executable)?;
    let bundle_bytes = directory_bytes(&bundle)?;
    if ledger.values().sum::<u64>() != bundle_bytes {
        return Err(Failure::Internal(format!(
            "the ledger attributes {} of the bundle's {bundle_bytes} bytes",
            ledger.values().sum::<u64>()
        )));
    }
    let product = Product {
        bundle_bytes,
        bundle,
        executable,
        identifier,
        executable_bytes,
        ledger,
    };
    fs::write(
        out.join("product.json"),
        serde_json::to_vec_pretty(&product).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    Ok(product)
}

pub(super) fn directory_bytes(path: &Path) -> Result<u64> {
    let mut bytes = 0;
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        bytes += if entry.path().is_dir() {
            directory_bytes(&entry.path())?
        } else {
            entry.metadata().map_err(|e| e.to_string())?.len()
        };
    }
    Ok(bytes)
}

pub(super) struct MarkerExpectations<'a> {
    pub flavor: &'a str,
    pub platform: &'a str,
    pub development: bool,
    pub reference: bool,
    pub resident: bool,
    pub launch_marks: bool,
    pub notes_checks: bool,
    pub observed: bool,
    pub own_observed: bool,
    pub admits_canvas: bool,
    pub sites_symbol: &'a str,
}

pub(super) fn verify_executable_markers(
    index: &crate::selection::SymbolIndex<'_>,
    binary: &[u8],
    expect: MarkerExpectations<'_>,
) -> Result<()> {
    let holds = |text: &str| binary.windows(text.len()).any(|w| w == text.as_bytes());
    let sites_linked = if expect.development {
        index.has_c_symbol(expect.sites_symbol)
    } else {
        index.has_c_suffix("_development_sites")
    };
    let markers = [
        (
            "exact_host_create",
            index.has_c_symbol("exact_host_create"),
            expect.resident,
        ),
        (
            "--open-own-url",
            holds("--open-own-url"),
            expect.development,
        ),
        ("ownURL", index.has_root("ownURL"), expect.development),
        (
            "org.exact.launch",
            holds("org.exact.launch"),
            expect.launch_marks,
        ),
        (
            expect.sites_symbol,
            sites_linked,
            expect.development && !expect.reference,
        ),
        (
            "accessibility automation entry unavailable",
            holds("accessibility automation entry unavailable"),
            expect.notes_checks,
        ),
        (
            "revisionWork",
            !expect.reference && index.has_root("revisionWork"),
            expect.development && !expect.reference,
        ),
        (
            "sceneDidBecomeActive",
            index.has_root("sceneDidBecomeActive"),
            expect.development,
        ),
        (
            "org.exact.skeleton",
            holds("org.exact.skeleton"),
            expect.observed,
        ),
        (
            "exact-launch-mark",
            holds("exact-launch-mark"),
            expect.own_observed,
        ),
        (
            "exact_snapshot_admits_canvas",
            index.has_c_symbol("exact_snapshot_admits_canvas"),
            expect.admits_canvas,
        ),
    ];
    check_executable_markers(expect.flavor, expect.platform, &markers)
}

pub(super) fn check_executable_markers(
    flavor: &str,
    platform: &str,
    markers: &[(&str, bool, bool)],
) -> Result<()> {
    if let Some((marker, found, _)) = markers.iter().find(|(_, found, want)| found != want) {
        let message = if *found {
            format!(
                "the {flavor} {platform} executable holds {marker:?}; compile the self-open under DEVELOPMENT and the event log under OBSERVATION, and link the launch mark's report into the observed pair only"
            )
        } else {
            format!(
                "the {flavor} {platform} executable lacks {marker:?}, so its absence elsewhere proves nothing; name a marker the instrument links"
            )
        };
        return Err(Failure::finding(
            message,
            &[
                "cargo",
                "run",
                "-p",
                "exact-apple-tool",
                "--",
                "build",
                platform,
            ],
        ));
    }
    Ok(())
}

/// Recreate the bundle to drop removed providers and all standalone icons
/// from the previous catalog, including sizes the new build no longer uses.
pub(super) fn prepare_bundle(bundle: &Path) -> Result<()> {
    if bundle.is_symlink() {
        return Err("product bundle cannot be a symlink".into());
    }
    if bundle.join("ExactModules.json").is_file()
        || bundle.join("Frameworks").is_dir()
        || bundle.join("Assets.car").is_file()
    {
        fs::remove_dir_all(bundle).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(bundle).map_err(|e| e.to_string())?;
    Ok(())
}

/// Strip the linked executable, write `Info.plist`, ad-hoc sign simulator bundles, and record the product.
pub(super) fn finalize_bundle(
    out: &Path,
    bundle: PathBuf,
    executable: PathBuf,
    identifier: String,
    plist: &str,
    simulator: bool,
) -> Result<Product> {
    crate::run("xcrun", &["strip".into(), executable.display().to_string()])?;
    fs::write(bundle.join("Info.plist"), plist).map_err(|e| e.to_string())?;
    if simulator {
        native_views::sign_frameworks(&bundle, "-", false)?;
        crate::run(
            "/usr/bin/codesign",
            &[
                "--force".into(),
                "--sign".into(),
                "-".into(),
                bundle.display().to_string(),
            ],
        )?;
    }
    record_product(out, bundle, executable, identifier)
}
