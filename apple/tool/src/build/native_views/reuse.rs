//! Compiler-owned dependency resolution for local development (LLP 1172.008.002 D3).
use crate::{run, run_swift, strings, swift_module_cache, Result};
use std::fs;
use std::path::{Path, PathBuf};

/// Lock a Core target through linking. Swift resolves imports anew at the
/// same path for each app. Only its job cache survives a change of app.
#[cfg(unix)]
pub fn core_slot(
    work: &Path,
    links: &str,
    slots: usize,
) -> std::io::Result<(PathBuf, PathBuf, fs::File)> {
    use std::os::unix::fs::{symlink, MetadataExt};
    let (slot, guard) = loop {
        let parent = fs::File::open(work)?;
        parent.lock()?;
        let slot = select_slot(&work.join("cores"), links, slots)?;
        let guard = fs::File::open(&slot)?;
        // A build waiting for this slot must not stall other registries.
        drop(parent);
        guard.lock()?;
        // Eviction may have won the race while we waited.
        if slot.try_exists()? && slot.metadata()?.ino() == guard.metadata()?.ino() {
            break (slot, guard);
        }
    };
    let imports = slot.join("imports");
    let cache = work.join("swift-cache");
    fs::create_dir_all(&cache)?;
    if imports.try_exists()? {
        fs::remove_dir_all(&imports)?;
    }
    fs::create_dir(&imports)?;
    symlink(cache, imports.join("swift-cache"))?;
    Ok((slot, imports, guard))
}

#[cfg(not(unix))]
pub fn core_slot(_: &Path, _: &str, _: usize) -> std::io::Result<(PathBuf, PathBuf, fs::File)> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(unix)]
fn select_slot(root: &Path, links: &str, slots: usize) -> std::io::Result<PathBuf> {
    use sha2::Digest;
    let active = root.join(format!("{:x}", sha2::Sha256::digest(links.as_bytes())));
    fs::create_dir_all(&active)?;
    fs::File::open(&active)?.set_modified(std::time::SystemTime::now())?;
    let mut cold = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let key = entry.file_name();
        if entry.path() != active
            && entry.file_type()?.is_dir()
            && key.len() == 64
            && key.as_encoded_bytes().iter().all(u8::is_ascii_hexdigit)
        {
            cold.push((entry.metadata()?.modified()?, entry.path()));
        }
    }
    cold.sort_unstable();
    let remove = cold.len().saturating_sub(slots.saturating_sub(1));
    for (_, path) in cold.into_iter().take(remove) {
        let guard = fs::File::open(&path)?;
        if guard.try_lock().is_ok() {
            fs::remove_dir_all(path)?;
        }
    }
    Ok(active)
}

pub(in crate::build) fn cache_flags(out: &Path) -> Result<Vec<String>> {
    let help = run("xcrun", &strings(&["swiftc", "-help-hidden"]))?;
    Ok(swift_cache_options(out, &help))
}

pub fn swift_cache_options(out: &Path, help: &str) -> Vec<String> {
    let mut command = Vec::new();
    let flags = [
        "-explicit-module-build",
        "-cache-compile-job",
        "-cas-path",
        "-pch-output-dir",
    ];
    if flags
        .iter()
        .all(|f| help.split_whitespace().any(|a| a == *f))
    {
        command.extend(strings(&flags[..3]));
        command.push(swift_module_cache(out).join("cas").display().to_string());
        command.extend(["-pch-output-dir".into(), out.display().to_string()]);
    }
    command
}

/// Give each optional SDK its own import path. A later build may deselect
/// it without removing other SDKs or exposing private provider modules.
pub(in crate::build) fn sdk_directory(
    out: &Path,
    name: &str,
    host: &mut Vec<String>,
) -> Result<PathBuf> {
    let dir = out.join("HostSDK").join(name);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    host.extend(["-I".into(), dir.display().to_string()]);
    Ok(dir)
}

/// Ask Clang to scan the selected SDK and headers on every invocation. The
/// compiler can replay the object only when that resolution still matches.
pub fn clock_object(out: &Path, args: &[String]) -> Result<PathBuf> {
    let path = out.join("Clock.o");
    let mut command = args.to_vec();
    let help = run("xcrun", &strings(&["clang", "-cc1", "--help"]))?;
    if help.contains("-fcache-compile-job") && help.contains("-fcas-path") {
        command.extend(strings(&[
            "-fdepscan=inline",
            "-Xclang",
            "-fcache-compile-job",
            "-Xclang",
            "-fcas-path",
            "-Xclang",
        ]));
        command.push(
            swift_module_cache(out)
                .join("clang-cas")
                .display()
                .to_string(),
        );
    }
    command.extend(["-o".to_owned(), path.display().to_string()]);
    run("xcrun", &command)?;
    Ok(path)
}

/// Build against the public, resilient declarations alone. In particular the
/// Swift scanner must never prefer a serialized registration implementation
/// over the textual interface or discover private imports of a provider.
pub fn host_object(out: &Path, args: &[String], sources: &[PathBuf]) -> Result<PathBuf> {
    let (command, object) = host_command(out, args, sources)?;
    run_swift(&command, out)?;
    Ok(object)
}

fn host_command(
    out: &Path,
    args: &[String],
    sources: &[PathBuf],
) -> Result<(Vec<String>, PathBuf)> {
    let stage = |dir: &Path, filename: &str| -> Result<()> {
        let dest = dir.join(filename);
        let bytes = fs::read(out.join(filename)).map_err(|e| format!("read {filename}: {e}"))?;
        if fs::read(&dest).ok().as_ref() != Some(&bytes) {
            fs::write(dest, bytes).map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    let api = out.join("HostAPI");
    fs::create_dir_all(&api).map_err(|e| e.to_string())?;
    for name in ["ExactModules", "ExactAppModules", "ExactRegistration"] {
        stage(&api, &format!("{name}.swiftinterface"))?;
    }
    let mut command = Vec::new();
    let mut it = args.iter().peekable();
    while let Some(arg) = it.next() {
        command.push(arg.clone());
        if arg == "-I" && it.next_if(|s| Path::new(s) == out).is_some() {
            command.push(api.display().to_string());
            command.extend(strings(&["-Xcc", "-I", "-Xcc"]));
            command.push(out.display().to_string());
        }
    }
    if args.windows(2).any(|pair| pair == ["-D", "TRANSPORT"]) {
        let dir = sdk_directory(out, "ExactTransport", &mut command)?;
        stage(&dir, "ExactTransport.swiftmodule")?;
    }
    command.extend(sources.iter().map(|s| s.display().to_string()));
    let path = out.join("ExactHost.o");
    command.extend([
        "-emit-object".into(),
        "-o".into(),
        path.display().to_string(),
    ]);
    if !command.iter().any(|arg| arg == "-cache-compile-job") {
        command.extend(cache_flags(out)?);
    }
    Ok((command, path))
}

#[cfg(test)]
#[path = "reuse_tests.rs"]
mod tests;
