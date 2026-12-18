//! Publish prepared artifacts only after every requested signature and ticket passes.
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn template_workspace(
    workspace: &Path,
    output: &Path,
) -> Result<(PathBuf, PathBuf, fs::File), String> {
    if let Some(root) = shared_root(workspace, output) {
        if let Ok(shared) = locked_work(root.join("dynamic")) {
            return Ok(shared);
        }
    }
    locked_work(output.to_owned())
}

fn locked_work(root: PathBuf) -> Result<(PathBuf, PathBuf, fs::File), String> {
    let work = super::compiler_work_dir(&root)?;
    let lock = fs::File::options()
        .create(true)
        .append(true)
        .open(work.join(".mac-build.lock"))
        .map_err(|e| format!("open build lock in {}: {e}", work.display()))?;
    lock.lock().map_err(|e| e.to_string())?;
    Ok((root, work, lock))
}

fn shared_root(workspace: &Path, output: &Path) -> Option<PathBuf> {
    let dev = workspace.join("target/dev-macos");
    // The CLI can serve an app in a different checkout. Keep its bundle
    // there, but validate and lock the template beside the CLI's sources.
    let checkout_app = output.ends_with("host")
        && output.ancestors().any(|dir| {
            dir.ends_with("target/dev-macos/apps")
                && dir.ancestors().nth(3).is_some_and(|root| {
                    root.join("loop/tables/units.toml").is_file()
                        && root.join("cli/tables/operations.toml").is_file()
                })
        });
    let source_app = (output.ends_with(".exact/dev-macos") || checkout_app)
        && workspace.join("loop/tables/units.toml").is_file();
    (output.starts_with(dev.join("apps")) || source_app).then_some(dev)
}

pub(super) fn native_workspace(
    workspace: &Path,
    output: &Path,
    links: &str,
) -> Option<(PathBuf, PathBuf, fs::File)> {
    let work = super::compiler_work_dir(&shared_root(workspace, output)?.join("native")).ok()?;
    let slots = std::env::var("EXACT_MACOS_CORE_SLOTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&count| count > 0)
        .unwrap_or(4);
    super::reuse::core_slot(&work, links, slots).ok()
}

pub(super) fn directory_bytes(path: &Path) -> std::io::Result<u64> {
    let mut total = 0;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if meta.is_dir() {
            total += directory_bytes(&entry.path())?;
        } else {
            total += meta.len();
        }
    }
    Ok(total)
}

pub(super) fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if !src.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else {
            if target.exists() {
                // Unlink before copying so codesign vnodes never collide (`Exact2 Trap 33`).
                let _ = fs::remove_file(&target);
            }
            fs::copy(&path, &target)
                .map_err(|e| format!("copy {} -> {}: {e}", path.display(), target.display()))?;
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn exchange(a: &Path, b: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let a = CString::new(a.as_os_str().as_bytes())?;
    let b = CString::new(b.as_os_str().as_bytes())?;
    // SAFETY: Both paths are owned, NUL-terminated strings valid through this call.
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(target_os = "macos"))]
fn exchange(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("bundle exchange requires macOS"))
}

fn install(from: &Path, to: &Path, existed: bool) -> std::io::Result<()> {
    if existed {
        exchange(from, to)
    } else {
        fs::rename(from, to)
    }
}

/// Each pair names a staged artifact and its destination directory. On an error, reverse each completed rename
/// while the previous generation is still available in the staging directory.
pub(super) fn publish(
    stage: tempfile::TempDir,
    artifacts: &[(&Path, &Path)],
) -> Result<(), String> {
    let mut paths: Vec<(PathBuf, PathBuf, bool)> = vec![];
    for &(from, dest) in artifacts {
        if from.parent() != Some(stage.path()) {
            return Err("release artifact is outside its staging directory".into());
        }
        let to = dest.join(from.file_name().ok_or("missing artifact name")?);
        let kind = from
            .symlink_metadata()
            .map_err(|e| e.to_string())?
            .file_type();
        let existed = match to.symlink_metadata() {
            Ok(m) if m.file_type() == kind && !kind.is_symlink() => true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            _ => {
                return Err(format!(
                    "cannot replace {} with this artifact",
                    to.display()
                ))
            }
        };
        if existed
            && to
                .file_name()
                .is_some_and(|n| n == super::prebuilt::DIRECTORY)
        {
            for entry in fs::read_dir(&to).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                if !entry.file_type().map_err(|e| e.to_string())?.is_file()
                    || !matches!(entry.file_name().to_str(), Some("host.json" | "host.a"))
                {
                    return Err(format!("preserving unrelated files in {}", to.display()));
                }
            }
        }
        paths.push((from.to_path_buf(), to, existed));
    }
    for (index, (from, to, existed)) in paths.iter().enumerate() {
        if let Err(e) = install(from, to, *existed) {
            let mut message = format!("publish {}: {e}", to.display());
            let mut failed = false;
            for (old, new, swapped) in paths[..index].iter().rev() {
                if let Err(err) = install(new, old, *swapped) {
                    message.push_str(&format!(". Restore {}: {err}", new.display()));
                    failed = true;
                }
            }
            if failed {
                message.push_str(&format!(". Recover backups in {}", stage.keep().display()));
            }
            return Err(message);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "publish_tests.rs"]
mod tests;
