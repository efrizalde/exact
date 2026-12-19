//! Unsigned development host packers (`dev-sim` and `dev-device`, LLP 1242 D1–D2).
use super::*;
use exact_apple_stamp::{
    host_manifest::{
        current_kernel_schema_digest, empty_surface_set, sha256_hex, HostPackManifest,
        HostTemplate, PlanFormatContract, SdkMetadata, HOST_MANIFEST_REL_PATH,
        HOST_MANIFEST_SCHEMA_VERSION,
    },
    manifest_impact::CORE_ADMISSION_DIGEST,
};

fn detect_sdk_metadata(simulator: bool) -> Result<SdkMetadata> {
    let (_, platform_name, _) = catalogue::names(simulator);
    let query = |flag: &str| run("xcrun", &strings(&["--sdk", platform_name, flag]));
    let platform_version = query("--show-sdk-version")?;
    let build = query("--show-sdk-build-version")?;
    let xcode_out = run("xcodebuild", &strings(&["-version"]))?;
    let mut xcode = "1600".to_string();
    let mut xcode_build = "16A242d".to_string();
    for line in xcode_out.lines() {
        if let Some(ver) = line.strip_prefix("Xcode ") {
            let parts: Vec<u32> = ver
                .trim()
                .split('.')
                .filter_map(|p| p.parse().ok())
                .collect();
            xcode = format!(
                "{:02}{}0",
                parts.first().copied().unwrap_or(16),
                parts.get(1).copied().unwrap_or(0)
            );
        } else if let Some(b) = line.strip_prefix("Build version ") {
            xcode_build = b.trim().to_string();
        }
    }
    Ok(SdkMetadata {
        name: format!("{platform_name}{platform_version}"),
        build,
        platform_name: platform_name.into(),
        platform_version,
        minimum_os_version: "16.0".into(),
        xcode,
        xcode_build,
    })
}

fn validate_commit(commit: &str) -> Result<String> {
    if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid 40-hex commit {commit:?}").into());
    }
    Ok(commit.to_ascii_lowercase())
}

struct PackSpec<'a> {
    id: &'a str,
    engine: &'a str,
    simulator: bool,
    core_admission_digest: Option<String>,
    bundle_src: &'a Path,
    link_map_path: &'a Path,
}

fn emit_pack(out: &Path, commit: &str, spec: PackSpec<'_>) -> Result<PathBuf> {
    let commit = validate_commit(commit)?;
    let bundle_rel = format!("apple/{}/Hello.app", spec.id);
    let bundle_dst = out.join(&bundle_rel);
    if bundle_dst.exists() {
        fs::remove_dir_all(&bundle_dst).map_err(|e| e.to_string())?;
    }
    resident::copy(spec.bundle_src, &bundle_dst)?;
    if bundle_dst.join("_CodeSignature").exists() {
        fs::remove_dir_all(bundle_dst.join("_CodeSignature")).map_err(|e| e.to_string())?;
    }
    // Strip placeholder per-app payloads; the stamper writes the target app's own plan,
    // development tables, and baked vectors, and `verify-payload` admits only the host
    // Mach-O binary and bundle metadata.
    for placeholder in [
        "hello.plan",
        "hello.sites",
        "hello.selections",
        "vectors.bin",
    ] {
        let p = bundle_dst.join(placeholder);
        if p.is_file() {
            fs::remove_file(&p).map_err(|e| e.to_string())?;
        }
    }
    // The local simulator product is ad hoc signed. The signature is also
    // embedded in its Mach-O, independently of the bundle's signature files.
    if spec.simulator {
        run(
            "/usr/bin/codesign",
            &[
                "--remove-signature".into(),
                bundle_dst.join("Hello").display().to_string(),
            ],
        )?;
    }
    let exec_bytes = fs::read(bundle_dst.join("Hello")).map_err(|e| e.to_string())?;
    let host_bytes = exec_bytes.len() as u64;
    let executable_sha256 = sha256_hex(&exec_bytes);
    let link_map = fs::read(spec.link_map_path).map_err(|e| e.to_string())?;
    let base_ledger = ledger::of_link_map(&link_map, host_bytes)?;
    let ledger_rel = format!("apple/{}/ledger.json", spec.id);
    fs::write(
        out.join(&ledger_rel),
        serde_json::to_vec_pretty(&base_ledger).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let manifest = HostPackManifest {
        schema_version: HOST_MANIFEST_SCHEMA_VERSION,
        commit: commit.clone(),
        target: catalogue::target(spec.simulator).into(),
        plan_format_version: exact_plan::FORMAT_VERSION,
        plan_format_contract: PlanFormatContract::current(),
        kernel_schema_digest: current_kernel_schema_digest(),
        sdk: detect_sdk_metadata(spec.simulator)?,
        hosts: vec![HostTemplate {
            id: spec.id.into(),
            flavor: "development".into(),
            engine: spec.engine.into(),
            style_column: "web".into(),
            bundle_dir: bundle_rel,
            executable_name: "Hello".into(),
            executable_sha256,
            host_bytes,
            core_admission_digest: spec.core_admission_digest,
            surface_set: empty_surface_set(spec.id),
            required_privacy_apis: Vec::new(),
            ledger_path: Some(ledger_rel),
            symbols_id: Some(format!("exact-symbols-{}-{commit}.tar.zst", spec.id)),
        }],
    };
    module_pack::pack(out, &manifest, spec.simulator)?;
    let manifest_path = out.join(HOST_MANIFEST_REL_PATH);
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(manifest_path)
}

/// Packs an unsigned `dev-sim` (`ios-sim-host`, `PLATFORM_IOSSIMULATOR = 7`) directory
/// with `apple/manifest.json`, `apple/dev-sim/Hello.app`, and compact `ledger.json`.
pub fn pack_dev_sim(out: &Path, commit: &str) -> Result<PathBuf> {
    let prepared = prebuilt::prepare_for(ResidentKind::Core, |_| Ok(()))?;
    emit_pack(
        out,
        commit,
        PackSpec {
            id: "dev-sim",
            engine: "interim",
            simulator: true,
            core_admission_digest: None,
            bundle_src: &prepared.host.join("Hello.app"),
            link_map_path: &prepared.host.join("link.map"),
        },
    )
}

/// Packs an unsigned `dev-device` (`ios-dev-host`, `PLATFORM_IOS = 2`) directory on
/// `engine/core` (`StyleColumn::Web`, unconditional `URLSession`, compiled without
/// `-D RESIDENT`) with `apple/manifest.json`, `apple/dev-device/Hello.app`, and `ledger.json`.
pub fn pack_dev_device(out: &Path, commit: &str) -> Result<PathBuf> {
    let product = core_product::build_dev_device()?;
    let host_dir = product
        .bundle
        .parent()
        .ok_or("dev-device bundle has no parent directory")?;
    emit_pack(
        out,
        commit,
        PackSpec {
            id: "dev-device",
            engine: "core",
            simulator: false,
            core_admission_digest: Some(CORE_ADMISSION_DIGEST.into()),
            bundle_src: &product.bundle,
            link_map_path: &host_dir.join("link.map"),
        },
    )
}
