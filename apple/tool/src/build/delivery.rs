use super::*;
use sha2::{Digest, Sha256};

/// The C declarations of the delivery link unit, kept beside its source.
pub(super) const C_HEADER: &str = include_str!("../../../delivery/include/exact_delivery.h");

/// Validates `app_dir/delivery.json` when present (a build keeps the wall-clock root expiry
/// check that launch omits), appends the delivery header and Swift host source, and returns
/// the canonical JSON bytes to embed in the app bundle. An app without it gets nothing.
pub fn prepare(
    app_dir: &Path,
    header: &mut String,
    sources: &mut Vec<PathBuf>,
    packages: &native_views::local::Packages,
) -> Result<Option<Vec<u8>>> {
    let Some(mut cfg) = read(app_dir)? else {
        return Ok(None);
    };
    if let Some(bytes) = &packages.receipt {
        let release: exact_module_schema::local::Release =
            serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        cfg.linked_capabilities
            .extend(release.delivery_capabilities());
    }
    let bytes = serde_json::to_vec(&cfg).map_err(|e| format!("serialize delivery.json: {e}"))?;
    exact_delivery::DeliveryBootstrap::parse_and_validate(&bytes)
        .map_err(|e| format!("generated delivery.json: {e}"))?;
    header.push_str(C_HEADER);
    sources.push(root().join("apple/delivery/swift/DeliveryHost.swift"));
    Ok(Some(bytes))
}

fn read(app_dir: &Path) -> Result<Option<exact_delivery::DeliveryBootstrap>> {
    let path = app_dir.join("delivery.json");
    if !path.is_file() {
        return Ok(None);
    }
    let raw = fs::read(&path).map_err(|e| {
        format!(
            "read {}: {e}; supply a readable delivery.json",
            path.display()
        )
    })?;
    let (cfg, _) = exact_delivery::DeliveryBootstrap::parse_and_validate(&raw).map_err(|e| {
        format!(
            "invalid {}: {e}; fix the signed root or delivery.json fields",
            path.display()
        )
    })?;
    use exact_module_schema::local::Release;
    if cfg
        .linked_capabilities
        .iter()
        .any(|item| item.starts_with(Release::CAPABILITY_PREFIX))
    {
        return Err("delivery.json cannot grant native module capabilities; these come from the linked providers".into());
    }
    Ok(Some(cfg))
}

pub(crate) fn check_ios(
    plan: &exact_plan::Plan,
    linked: impl FnOnce() -> Result<bool>,
) -> Option<(&'static str, String)> {
    let (key, missing) = exact_apple_stamp::classify::unlinked_delivery(plan)?;
    if exact_core_plan::any_command(plan, |name, n| {
        name == exact_core_plan::DELIVERY_CHECK && n != 0
    }) {
        return Some((key, "Call deliveryCheck() without arguments. The installed delivery.json supplies the origin.".into()));
    }
    match linked() {
        Ok(true) => None,
        Ok(false) => Some((key, missing.into())),
        Err(error) => Some((key, error.to_string())),
    }
}

pub(crate) fn configured(app_dir: &Path) -> Result<bool> {
    read(app_dir).map(|cfg| cfg.is_some())
}

pub(super) fn link_checks(prefix: &str, header: &mut String, swift: &mut String) {
    *header += &format!(
        "bool {prefix}take_delivery_check(void *);\nbool {prefix}delivery_checked(void *, uint8_t, uint64_t, bool);\n"
    );
    *swift += &format!(
        "let takeDeliveryCheck = {prefix}take_delivery_check\nlet deliveryChecked = {prefix}delivery_checked\n"
    );
    *swift += "extension DeliveryHost.CheckStatus { var code: UInt8 { switch self {\n";
    for (code, name) in exact_core_plan::host_facts::DELIVERY_CHECK_STATES
        .iter()
        .enumerate()
    {
        *swift += &format!("case .{name}: return {code}\n");
    }
    *swift += "} } }\n";
    *swift += include_str!("../../../delivery/swift/Checks.swift");
}

/// The delivery hooks a build's `Links.swift` carries: none without `delivery.json`, the
/// session view's, or with them an origin product's start (not its probes), whose scene is
/// the account origin's for an account product.
pub(super) fn hooks(
    json: &Option<Vec<u8>>,
    origin: &Option<origin::Origin>,
    probe: Option<origin_product::Probe<'_>>,
) -> swift_hooks::DeliveryHooks {
    match (json, origin, probe) {
        (None, _, _) => swift_hooks::DeliveryHooks::None,
        (Some(_), Some(origin), None) if origin.account.is_some() => {
            swift_hooks::DeliveryHooks::Account
        }
        (Some(_), Some(_), None) => swift_hooks::DeliveryHooks::Origin,
        (Some(_), _, _) => swift_hooks::DeliveryHooks::View,
    }
}

/// Stages `hello.plan`, optional `app.ibc`, and delivery metadata (`delivery.json` +
/// `delivery-assets.json`) into `bundle` in one place.
pub(super) fn stage_bundle_assets(
    bundle: &Path,
    canonical: Option<&[u8]>,
    origin: Option<&origin::Origin>,
    plan: &[u8],
    ibc: Option<&[u8]>,
) -> Result<()> {
    let exls = exact_loader::exls::encode_for_plan(plan);
    write_bundle(bundle, canonical, origin, plan, ibc, exls.as_deref())?;
    fs::write(bundle.join("hello.plan"), plan).map_err(|e| e.to_string())?;
    for (name, bytes) in [("launch.exls", exls.as_deref()), ("app.ibc", ibc)] {
        let path = bundle.join(name);
        if let Some(bytes) = bytes {
            fs::write(&path, bytes).map_err(|e| e.to_string())?;
        } else if let Err(error) = fs::remove_file(&path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                return Err(format!("could not remove stale {name} ({error})").into());
            }
        }
    }
    Ok(())
}

/// Writes `delivery.json` and the digests of the assets the app launches from
/// (`delivery-assets.json`): `hello.plan` (or an origin product's `origin.plan`), plus `app.ibc`
/// when the app bundles an `ibex3` carrier and `launch.exls` when the plan has launch rows.
pub(super) fn write_bundle(
    bundle: &Path,
    canonical: Option<&[u8]>,
    origin: Option<&origin::Origin>,
    plan: &[u8],
    ibc: Option<&[u8]>,
    exls: Option<&[u8]>,
) -> Result<()> {
    match origin {
        Some(origin) => record(
            bundle,
            canonical,
            origin_product::RESOURCE,
            &origin.envelope,
            ibc,
            None,
        ),
        None => record(bundle, canonical, "hello.plan", plan, ibc, exls),
    }
}

pub fn record(
    bundle: &Path,
    canonical: Option<&[u8]>,
    name: &str,
    plan: &[u8],
    ibc: Option<&[u8]>,
    exls: Option<&[u8]>,
) -> Result<()> {
    let Some(canonical) = canonical else {
        return Ok(());
    };
    fs::write(bundle.join("delivery.json"), canonical).map_err(|e| e.to_string())?;
    let blob = |bytes: &[u8]| exact_delivery::Blob {
        sha256: Sha256::digest(bytes).into(),
        bytes: bytes.len() as u64,
    };
    let mut map = BTreeMap::from([(name, blob(plan))]);
    if let Some(ibc) = ibc {
        map.insert("app.ibc", blob(ibc));
    }
    if let Some(exls) = exls {
        map.insert("launch.exls", blob(exls));
    }
    let assets =
        serde_json::to_vec(&map).map_err(|e| format!("serialize delivery-assets.json: {e}"))?;
    fs::write(bundle.join("delivery-assets.json"), assets).map_err(|e| e.to_string().into())
}

/// Appends the delivery link unit beside the archive the app already selected, so delivery
/// adds only its own code and replaces nothing the app links (P9).
pub(super) fn link(args: &mut Vec<String>, delivery: bool, simulator: bool) -> Result<()> {
    if delivery {
        let archive = build_archive(catalogue::target(simulator), "delivery", None)?;
        args.push(archive.display().to_string());
    }
    Ok(())
}

/// Build the same delivery runtime on a non-UIKit Apple target.
pub fn target_archive(target: &str) -> Result<PathBuf> {
    build_archive(target, "delivery", None)
}

/// Builds the opt-in link unit `exact-apple-<unit>` (`delivery`, `auth` or `account-origin`)
/// as a static archive for `target` with the device recipe, through its wrapper snapshot like
/// every device archive. An hourly row builds it in the compiler directory it owns.
pub(super) fn build_archive(target: &str, unit: &str, paged_code: Option<bool>) -> Result<PathBuf> {
    let root = root();
    let library = format!("exact_apple_{}", unit.replace('-', "_"));
    let package = format!("exact-apple-{unit}");
    let name = format!("rust-{unit}");
    let target_dir = std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET")
        .map(|target| PathBuf::from(target).join(&name))
        .or_else(|| {
            std::env::var_os("EXACT_HOURLY_PRODUCTS")
                .map(|products| PathBuf::from(products).with_file_name(&name))
        })
        .unwrap_or_else(|| root.join("target/skelios").join(&name));
    let directory = target_dir.to_str().ok_or("the archive path is not UTF-8")?;
    let mut args = rust_archive_in(target, directory, &package);
    args.push("--message-format=json".into());
    let mut cargo = catalogue::device_cargo(&root, &target_dir, &mut args)?;
    if let Some(paged) = paged_code {
        origin_product::select_code(&mut cargo, paged);
    }
    let output = catalogue::run_recipe_command(&root, cargo, "cargo", &args)
        .map_err(|e| format!("{package} build failed for {target}: {e}"))?;
    core_product::artifact_archive(&output, &library)
        .ok_or_else(|| format!("Cargo did not report the {package} archive").into())
}

#[cfg(test)]
#[allow(dead_code)]
#[path = "../../../../delivery/tests/common/mod.rs"]
mod signed;

#[cfg(test)]
#[path = "delivery_tests.rs"]
mod tests;
