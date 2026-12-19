pub(super) const RELEASE_CONFIG: &str = "toolchain/device/release.toml";
pub(super) const REMAP_WRAPPER: &str = "toolchain/device/remap-rustc";

pub(super) fn names(simulator: bool) -> (&'static str, &'static str, &'static str) {
    if simulator {
        ("simulator", "iphonesimulator", "cache:apple-simulator")
    } else {
        ("device", "iphoneos", "cache:apple-device")
    }
}

pub(super) fn target(simulator: bool) -> &'static str {
    if simulator {
        "aarch64-apple-ios-sim"
    } else {
        "aarch64-apple-ios"
    }
}

pub(super) fn declared_build_environment(name: &str) -> bool {
    // The build-script output records for the catalogue's Cargo units.
    matches!(
        name,
        "EXACT_CORE_LINKS"
            | "EXACT_ORIGIN_CODE"
            | "ICU4X_DATA_DIR"
            | "LIBC_BUILD_VERBOSE"
            | "RUSTC_BOOTSTRAP"
            | "RUST_LIBC_UNSTABLE_FREEBSD_VERSION"
    )
}

/// What `input-check` reads, where Cargo's records of the host recipes put it.
#[derive(Debug, PartialEq)]
pub struct HostInputs {
    pub check: PathBuf,
    pub session: PathBuf,
    pub development: PathBuf,
}

pub(super) fn run_recipe_command(
    workspace: &Path,
    command: std::process::Command,
    program: &str,
    args: &[String],
) -> Result<String> {
    let output = run_recipe_output(workspace, command, program, args)?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

fn run_recipe_output(
    workspace: &Path,
    mut command: std::process::Command,
    program: &str,
    args: &[String],
) -> Result<std::process::Output> {
    let output = command
        .current_dir(workspace)
        .args(args)
        .output()
        .map_err(|error| {
            Failure::environment(format!(
                "cannot start {program}: {error}; check the pinned toolchain"
            ))
        })?;
    if !output.status.success() {
        return Err(Failure::Internal(format!(
            "{program} {} refused ({}):\n{}\n{}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(output)
}
