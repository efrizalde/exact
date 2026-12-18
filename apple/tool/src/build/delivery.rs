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
    let (mut cfg, _) =
        exact_delivery::DeliveryBootstrap::parse_and_validate(&raw).map_err(|e| {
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
    if let Some(bytes) = &packages.receipt {
        let release: Release = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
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
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    #[test]
    fn signed_local_updates_check_the_linked_provider_and_restore_the_last_good_plan() {
        use super::signed::{blob, boot, Fixture, NOW, SCHEMA};
        use exact_delivery::{ActiveRelease, Error};
        use exact_module_schema::{local, Target};
        use std::io::Read;

        let mut fixture = Fixture::new();
        let source = root().join("apps/frame");
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path();
        let module = Path::new("modules/camera");
        fs::create_dir_all(app.join(module).join("ios")).unwrap();
        for item in [
            "app.json",
            "modules/camera/module.contract",
            "modules/camera/ios/Camera.swift",
            "modules/camera/ios/Capture.swift",
            "modules/camera/ios/Sample.swift",
            "modules/camera/ios/Viewfinder.swift",
        ] {
            fs::copy(source.join(item), app.join(item)).unwrap();
        }
        let original = fs::read_to_string(source.join("app.contract")).unwrap();
        let compile = |color: &str| {
            fs::write(app.join("app.contract"), original.replace("#FF582D", color)).unwrap();
            let plan = contract::compile_path(&app.join("app.contract")).unwrap();
            let receipt = local::inspect(app, &plan, Target::Ios).unwrap();
            (plan, receipt)
        };
        let (plan, linked) = compile("#FF582D");
        let packages = native_views::local::ios(&plan, app).unwrap();
        let config = bootstrap(&signed_root());
        let mut forged = config.clone();
        forged["linked_capabilities"] = serde_json::json!(["exact.module.v1.injected"]);
        fs::write(app.join("delivery.json"), forged.to_string()).unwrap();
        let err = prepare(app, &mut String::new(), &mut vec![], &packages).unwrap_err();
        assert!(err
            .to_string()
            .contains("cannot grant native module capabilities"));
        fs::write(app.join("delivery.json"), config.to_string()).unwrap();
        let bytes = prepare(app, &mut String::new(), &mut vec![], &packages)
            .unwrap()
            .unwrap();
        let cfg: exact_delivery::DeliveryBootstrap = serde_json::from_slice(&bytes).unwrap();
        fixture.envelope.target = cfg.target;
        fixture.envelope.plan_format = exact_plan::FORMAT_VERSION;
        fixture.envelope.linked_capabilities = cfg.linked_capabilities;
        assert_eq!(
            fixture.envelope.linked_capabilities,
            linked.delivery_capabilities()
        );
        assert!(!fixture.envelope.linked_capabilities.is_empty());
        let mut store = fixture.open();
        let update = |sequence, color| {
            let (plan, receipt) = compile(color);
            let bytes = plan.encode();
            let mut manifest = fixture.manifest(&[("hello.plan", &bytes)]);
            manifest.linked_capabilities = receipt.delivery_capabilities();
            (fixture.signed(sequence, &manifest), bytes)
        };
        let install = |store: &mut exact_delivery::Delivery, seq, color| {
            let (signed, bytes) = update(seq, color);
            let id = store.stage_update(signed.input(), SCHEMA).unwrap();
            store
                .stage_blob(id, blob(&bytes).sha256, &bytes[..])
                .unwrap();
            store.activate_at(id, SCHEMA, || Some(NOW)).unwrap();
            (id, bytes)
        };
        let (healthy, bytes) = install(&mut store, 1, "#010203");
        let attempt = boot(&mut store, healthy);
        store.mark_first_pixel(attempt, 1).unwrap();
        store.mark_healthy(attempt, 30_001).unwrap();
        let (bad, _) = install(&mut store, 2, "#A0B0C0");
        let attempt = boot(&mut store, bad);
        store.mark_first_pixel(attempt, 1).unwrap();
        let restored = store
            .report_unhealthy(attempt, "regression", SCHEMA, 2)
            .unwrap();
        assert_eq!(restored, ActiveRelease::Staged(healthy));
        fs::write(app.join(module).join("ios/Sample.swift"), "// new provider").unwrap();
        let (changed, _) = update(3, "#112233");
        assert!(matches!(
            store.stage_update(changed.input(), SCHEMA),
            Err(Error::Envelope(_))
        ));
        let mut store = fixture.restart(store);
        assert_eq!(store.select_launch().unwrap(), restored);
        let mut saved = vec![];
        store
            .open_generation(restored)
            .unwrap()
            .open_asset("hello.plan")
            .unwrap()
            .read_to_end(&mut saved)
            .unwrap();
        assert_eq!(saved, bytes);
        assert_ne!(saved, plan.encode());
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// A self-signed root for `app.exact.apple`/`prod`, valid for the next 90 days.
    fn signed_root() -> String {
        let key = Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap();
        let public = key.public_key().as_ref();
        let entry = format!("{} {}", hex(&Sha256::digest(public)), hex(public));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let payload = format!(
            "exact-trust-v1:root\ndomain app.exact.apple\nchannel prod\nversion 1\n\
             issued_at {}\nexpires_at {}\nfreshness automated:86400\n\
             max_targets_validity 86400\nroot_threshold 1\nroot_keys 1\n{entry}\n\
             targets_threshold 1\ntargets_keys 1\n{entry}\ntimestamp_threshold 1\n\
             timestamp_keys 1\n{entry}",
            now - 60,
            now + 86_400 * 90
        );
        let sig = key.sign(payload.as_bytes());
        let key_id = hex(&Sha256::digest(public));
        format!("{payload}\n---\nsig {key_id} {}\n", hex(sig.as_ref()))
    }

    fn bootstrap(root_text: &str) -> serde_json::Value {
        serde_json::json!({
            "domain": "app.exact.apple",
            "channel": "prod",
            "origin": "https://updates.exact.example/app/metadata.json",
            "root_version": 1,
            "root_text": root_text,
            "target": "ios-arm64",
            "runtime_abi": 1,
            "plan_format": 1,
            "schema_version": 1
        })
    }

    #[test]
    fn prepare_selects_delivery_only_for_a_valid_signed_bootstrap() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut header, mut sources) = (String::new(), Vec::new());
        let packages = native_views::local::Packages::default();
        assert!(prepare(tmp.path(), &mut header, &mut sources, &packages)
            .unwrap()
            .is_none());
        assert!(header.is_empty() && sources.is_empty());

        // Only the signature differs from a valid bootstrap, so the refusal is the signature's.
        let root = signed_root();
        let sig = root.rfind(' ').unwrap() + 1;
        let flipped = if &root[sig..sig + 1] == "0" { "1" } else { "0" };
        let forged = format!("{}{flipped}{}", &root[..sig], &root[sig + 1..]);
        let path = tmp.path().join("delivery.json");
        fs::write(&path, bootstrap(&forged).to_string()).unwrap();
        let err = prepare(tmp.path(), &mut header, &mut sources, &packages).unwrap_err();
        assert!(
            err.to_string().contains("InsufficientSignatures"),
            "a forged root must be refused by its signature, got: {err}"
        );
        assert!(header.is_empty() && sources.is_empty());

        fs::write(&path, bootstrap(&root).to_string()).unwrap();
        let canonical = prepare(tmp.path(), &mut header, &mut sources, &packages)
            .unwrap()
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&canonical).unwrap();
        assert_eq!(parsed["origin"], bootstrap(&root)["origin"]);
        assert_eq!(header, C_HEADER);
        assert!(header.contains("exact_delivery_crash_marker_retain"));
        assert!(sources[0].ends_with("apple/delivery/swift/DeliveryHost.swift"));
    }

    #[test]
    fn staging_refuses_an_optional_asset_it_cannot_remove() {
        for name in ["app.ibc", "launch.exls"] {
            let bundle = tempfile::tempdir().unwrap();
            let path = bundle.path().join(name);
            let stage = || stage_bundle_assets(bundle.path(), None, None, b"plan", None);
            fs::write(&path, b"stale").unwrap();
            stage().unwrap();
            assert!(!path.exists());
            fs::create_dir(&path).unwrap();
            assert!(stage().unwrap_err().to_string().contains(name));
        }
    }

    #[test]
    fn bundle_records_the_plan_digest_only_for_delivery_apps() {
        let tmp = tempfile::tempdir().unwrap();
        write_bundle(tmp.path(), None, None, b"plan", None, None).unwrap();
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);

        write_bundle(tmp.path(), Some(b"{}"), None, b"plan", None, None).unwrap();
        let assets: BTreeMap<String, exact_delivery::Blob> =
            serde_json::from_slice(&fs::read(tmp.path().join("delivery-assets.json")).unwrap())
                .unwrap();
        assert_eq!(assets.keys().collect::<Vec<_>>(), ["hello.plan"]);
        let plan = assets["hello.plan"];
        assert_eq!(plan.bytes, 4);
        assert_eq!(plan.sha256, <[u8; 32]>::from(Sha256::digest(b"plan")));
        assert_eq!(fs::read(tmp.path().join("delivery.json")).unwrap(), b"{}");

        // When an app bundles `app.ibc` and `launch.exls`, delivery-assets.json records all digests atomically.
        let with_ibc = tempfile::tempdir().unwrap();
        write_bundle(
            with_ibc.path(),
            Some(b"{}"),
            None,
            b"plan",
            Some(b"IBC2-payload"),
            Some(b"EXLS-bytes"),
        )
        .unwrap();
        let assets: BTreeMap<String, exact_delivery::Blob> = serde_json::from_slice(
            &fs::read(with_ibc.path().join("delivery-assets.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            assets.keys().collect::<Vec<_>>(),
            ["app.ibc", "hello.plan", "launch.exls"]
        );
        assert_eq!(assets["app.ibc"].bytes, 12);
        assert_eq!(assets["launch.exls"].bytes, 10);
        assert_eq!(
            assets["app.ibc"].sha256,
            <[u8; 32]>::from(Sha256::digest(b"IBC2-payload"))
        );

        // An origin product launches from its envelope, so that is the asset recorded.
        let origin = tempfile::tempdir().unwrap();
        record(
            origin.path(),
            Some(b"{}"),
            origin_product::RESOURCE,
            b"envelope",
            None,
            None,
        )
        .unwrap();
        let assets: BTreeMap<String, exact_delivery::Blob> =
            serde_json::from_slice(&fs::read(origin.path().join("delivery-assets.json")).unwrap())
                .unwrap();
        assert_eq!(assets.keys().collect::<Vec<_>>(), ["origin.plan"]);
        assert_eq!(assets["origin.plan"].bytes, 8);

        let mut args = vec!["libexact_apple_session.a".to_string()];
        link(&mut args, false, true).unwrap();
        assert_eq!(
            args,
            ["libexact_apple_session.a"],
            "no delivery, no link unit"
        );
    }
}
