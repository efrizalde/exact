//! Ad hoc signing for stamped iOS development bundles (LLP 1242 D3).

use exact_apple_stamp::SdkTarget;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const SIGNER_VARIABLE: &str = "EXACT_IOS_SIGNER";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signer {
    Codesign(PathBuf),
    Rcodesign(PathBuf),
}

impl Signer {
    pub(crate) fn codesign() -> Self {
        Self::Codesign("/usr/bin/codesign".into())
    }

    // Simulator entitlements come from the linker sections. A device entitlement
    // file can stop the simulator from launching the app.
    pub(crate) fn command(&self, sdk: SdkTarget, bundle: &Path, entitlements: &Path) -> Command {
        let (program, args, flag): (&Path, &[&str], &str) = match self {
            Self::Codesign(path) => (path, &["--force", "--sign", "-"], "--entitlements"),
            Self::Rcodesign(path) => (path, &["sign"], "--entitlements-xml-file"),
        };
        let mut command = if cfg!(target_os = "macos") {
            crate::tool_command(program)
        } else {
            Command::new(program)
        };
        command.args(args);
        if sdk == SdkTarget::Device {
            command.arg(flag).arg(entitlements);
        }
        command.arg(bundle);
        command
    }

    pub fn sign(&self, sdk: SdkTarget, bundle: &Path, entitlements: &Path) -> Result<(), String> {
        let mut command = self.command(sdk, bundle, entitlements);
        // The CLI owns both streams for its result and build events.
        let result = command.output();
        let program = Path::new(command.get_program()).display();
        let output = result.map_err(|e| format!("cannot start {program}: {e}"))?;
        if !output.status.success() {
            let detail = String::from_utf8_lossy(&output.stderr);
            let message = format!("{program} failed ({})\n{detail}", output.status);
            return Err(message.trim_end().to_owned());
        }
        if !bundle.join("_CodeSignature/CodeResources").is_file() {
            return Err(format!(
                "{program} left the bundle without _CodeSignature/CodeResources"
            ));
        }
        Ok(())
    }
}

pub fn configured_for_stamp(unsigned: bool) -> Result<Option<Signer>, String> {
    if unsigned {
        return Ok(None);
    }
    if cfg!(target_os = "macos") {
        return Ok(Some(Signer::codesign()));
    }
    resolve(
        std::env::var_os(SIGNER_VARIABLE),
        std::env::var_os("PATH").as_deref(),
    )
    .map(Some)
}

fn executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    path.is_file()
}

pub(crate) fn resolve(
    configured: Option<OsString>,
    path: Option<&OsStr>,
) -> Result<Signer, String> {
    if let Some(value) = configured.filter(|value| !value.is_empty()) {
        // A bare filename must run the same file we checked, even if PATH has another copy.
        let program = std::path::absolute(value).map_err(|e| format!("{SIGNER_VARIABLE}: {e}"))?;
        if !executable(&program) {
            return Err(format!(
                "{SIGNER_VARIABLE} points at {}, which is not an executable file",
                program.display()
            ));
        }
        return Ok(if program.file_name() == Some(OsStr::new("codesign")) {
            Signer::Codesign(program)
        } else {
            Signer::Rcodesign(program)
        });
    }
    std::env::split_paths(path.unwrap_or_default())
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join("rcodesign"))
        .find(|candidate| executable(candidate))
        .map(Signer::Rcodesign)
        .ok_or_else(|| {
            format!("No rcodesign on PATH. Set {SIGNER_VARIABLE} to its path or pass `--unsigned`.")
        })
}
