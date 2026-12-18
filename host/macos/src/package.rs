//! Mac release publication (LLP 1258.002). All fallible packaging takes place
//! beside the destination before any previous product is exchanged.
use crate::MacosProduct;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MacosPackage {
    pub dmg: PathBuf,
    pub dmg_bytes: u64,
    pub dsym_archive: Option<PathBuf>,
    pub hardened_runtime: bool,
}

#[derive(Default)]
pub struct ReleaseOptions<'a> {
    pub dmg: bool,
    pub notary_profile: Option<&'a str>,
    pub host_pack: Option<&'a Path>,
    pub export_host_pack: bool,
}

pub(super) fn private_stage(dir: &Path, prefix: &str) -> Result<tempfile::TempDir, String> {
    let mut stage = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        stage.permissions(fs::Permissions::from_mode(0o700));
    }
    stage
        .prefix(prefix)
        .tempdir_in(dir)
        .map_err(|e| format!("stage artifacts in {}: {e}", dir.display()))
}

pub(super) fn checked(cmd: &mut Command, op: &str) -> Result<Output, String> {
    let output = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{op}: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "{op} ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output)
}

pub(super) fn verify(path: &Path) -> Result<(), String> {
    checked(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(path),
        "verify signature with codesign",
    )?;
    Ok(())
}

fn accepted(response: &[u8]) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Submission {
        id: String,
        status: String,
    }
    let reply: Submission = serde_json::from_slice(response)
        .map_err(|e| format!("notarytool returned no usable submission result: {e}"))?;
    if reply.id.trim().is_empty() || reply.status != "Accepted" {
        return Err(format!(
            "notarization status {} for submission {}. Inspect the submission with xcrun notarytool log",
            reply.status, reply.id
        ));
    }
    Ok(())
}

pub(super) fn notarize(item: &Path, profile: &str) -> Result<(), String> {
    let is_app = item.extension().is_some_and(|x| x == "app");
    let mut upload = item.to_owned();
    if is_app {
        upload.set_extension("zip");
        checked(
            Command::new("/usr/bin/ditto")
                .args(["-c", "-k", "--keepParent"])
                .arg(item)
                .arg(&upload),
            "prepare app for notarization",
        )?;
    }
    let result = checked(
        Command::new("/usr/bin/xcrun")
            .args(["notarytool", "submit"])
            .arg(&upload)
            .args([
                "--keychain-profile",
                profile,
                "--wait",
                "--timeout",
                "30m",
                "--output-format",
                "json",
            ]),
        "submit for notarization",
    )?;
    accepted(&result.stdout)?;
    for action in ["staple", "validate"] {
        checked(
            Command::new("/usr/bin/xcrun")
                .args(["stapler", action])
                .arg(item),
            "apply and validate notarization ticket",
        )?;
    }
    verify(item)
}

// A missing disk image service can leave hdiutil waiting indefinitely.
// Keep stderr off the pipe so it cannot hold up either side.
fn run_disk_image(cmd: &mut Command, workspace: &Path, timeout: Duration) -> Result<(), String> {
    let log = workspace.join("disk-image.log");
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(fs::File::create(&log).map_err(|e| e.to_string())?)
        .spawn()
        .map_err(|e| format!("start hdiutil: {e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                let detail = fs::read_to_string(log).unwrap_or_default();
                return Err(format!("hdiutil failed ({status}): {}", detail.trim()));
            }
            Ok(None) if start.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(100));
            }
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match result {
                    Err(e) => format!("wait for hdiutil: {e}"),
                    _ => format!(
                        "hdiutil timed out after {} seconds. Check disk image services or omit --dmg",
                        timeout.as_secs()
                    ),
                });
            }
        }
    }
}

/// Also used by callers that already built a signed bundle.
pub fn package_dmg(
    product: &MacosProduct,
    out_dir: &Path,
    signing_identity: Option<&str>,
) -> Result<MacosPackage, String> {
    stage_image(product, out_dir, signing_identity, None)
}

pub(super) fn stage_image(
    product: &MacosProduct,
    out_dir: &Path,
    signing_identity: Option<&str>,
    notary: Option<&str>,
) -> Result<MacosPackage, String> {
    if !cfg!(target_os = "macos") {
        return Err("packaging a macOS .dmg requires macOS".into());
    }
    let identity = signing_identity.map(str::trim).filter(|s| !s.is_empty());
    let stem = product
        .bundle
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or("invalid .app bundle path")?;
    fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let tmp = private_stage(out_dir, ".package-")?;
    let stage = tmp.path().join("contents");
    fs::create_dir(&stage).map_err(|e| e.to_string())?;
    let staged_app = stage.join(format!("{stem}.app"));
    checked(
        Command::new("/usr/bin/ditto")
            .arg(&product.bundle)
            .arg(&staged_app),
        "stage app for disk image",
    )?;
    if product.signed || product.hardened_runtime {
        verify(&staged_app)?;
    }
    if let Some(id) = identity.filter(|_| !product.hardened_runtime) {
        checked(
            Command::new("/usr/bin/codesign")
                .args([
                    "--force",
                    "--options",
                    "runtime",
                    "--timestamp",
                    "--sign",
                    id,
                ])
                .arg(&staged_app),
            "sign staged app",
        )?;
        verify(&staged_app)?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink("/Applications", stage.join("Applications"))
        .map_err(|e| format!("create Applications link: {e}"))?;
    let image = tmp.path().join(format!("{stem}.dmg"));
    let dmg = out_dir.join(format!("{stem}.dmg"));
    // Write HFS+ without attaching a temporary volume. The usual create
    // -srcfolder needs a mount and may hang in a headless build session.
    let raw = tmp.path().join(".source.dmg");
    run_disk_image(
        Command::new("/usr/bin/hdiutil")
            .args(["makehybrid", "-hfs", "-hfs-volume-name", stem, "-o"])
            .arg(&raw)
            .arg(&stage),
        tmp.path(),
        Duration::from_secs(120),
    )?;
    run_disk_image(
        Command::new("/usr/bin/hdiutil")
            .args(["convert", "-format", "UDZO", "-o"])
            .arg(&image)
            .arg(&raw),
        tmp.path(),
        Duration::from_secs(120),
    )?;
    run_disk_image(
        Command::new("/usr/bin/hdiutil").arg("verify").arg(&image),
        tmp.path(),
        Duration::from_secs(120),
    )?;
    if let Some(id) = identity {
        checked(
            Command::new("/usr/bin/codesign")
                .args(["--force", "--timestamp", "--sign", id])
                .arg(&image),
            "sign disk image",
        )?;
        verify(&image)?;
    }
    if let Some(profile) = notary {
        notarize(&image, profile)?;
    }
    let dmg_bytes = fs::metadata(&image).map_err(|e| e.to_string())?.len();
    fs::rename(&image, &dmg).map_err(|e| format!("publish disk image: {e}"))?;
    Ok(MacosPackage {
        dmg,
        dmg_bytes,
        dsym_archive: product.dsym_archive.clone(),
        hardened_runtime: product.hardened_runtime || identity.is_some(),
    })
}

pub use package_dmg as package_release;

#[cfg(test)]
#[path = "package_tests.rs"]
mod tests;
