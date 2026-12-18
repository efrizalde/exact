use crate::{check_name, SecretError, TypedBackend};
use std::borrow::Borrow;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

mod directory;
use directory::Directory;
mod oauth;
#[cfg(all(target_os = "linux", feature = "linux-service"))]
pub(crate) use oauth::keyring::{KeyringGuard, KeyringLocks};
pub use oauth::OAuthFileStore;

// The lease and the backend choice are nonsecret. Opening them must not
// announce or authorize a credential fallback.
#[cfg(all(target_os = "linux", feature = "linux-service"))]
impl OAuthFileStore {
    pub(crate) fn coordination(dir: PathBuf) -> Result<Self, SecretError> {
        LoggedFileBackend {
            dir,
            journal: Arc::default(),
        }
        .oauth_store()
    }
}

/// Explicitly selected `0600` file backend.
/// Logs its use on initialization (LLP 1172.009 E5, LLP 1198 D2).
#[derive(Clone)]
pub struct LoggedFileBackend {
    dir: PathBuf,
    journal: Arc<Mutex<Vec<String>>>,
}

impl LoggedFileBackend {
    pub fn new(dir: impl Into<PathBuf>, journal: Arc<Mutex<Vec<String>>>) -> Self {
        let dir = dir.into();
        journal
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!(
                "secrets: falling back to 0600 files under {}",
                dir.display()
            ));
        Self { dir, journal }
    }

    pub fn journal(&self) -> Arc<Mutex<Vec<String>>> {
        Arc::clone(&self.journal)
    }
}

impl TypedBackend for LoggedFileBackend {
    fn read_typed(&self, name: &str) -> Result<Option<String>, SecretError> {
        #[cfg(unix)]
        return self.read_typed_with(name, Directory::open_search);
        #[cfg(not(unix))]
        {
            check_name(name)?;
            let path = store_path(&self.dir)?;
            check_entry(&path, true)?;
            Ok(read_file(&path.join(name))?)
        }
    }

    fn write_typed(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        self.write_typed_with(name, value, open_parent, File::sync_all)
    }
}

impl LoggedFileBackend {
    #[cfg(unix)]
    fn read_typed_with(
        &self,
        name: &str,
        open: impl FnOnce(&Path) -> io::Result<Directory>,
    ) -> Result<Option<String>, SecretError> {
        check_name(name)?;
        let path = store_path(&self.dir)?;
        match open(&path) {
            Ok(directory) => Ok(directory.read(name)?),
            #[cfg(any(target_os = "openbsd", target_os = "dragonfly"))]
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                Ok(Directory::read_search_only(&path, name)?)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn write_typed_with(
        &self,
        name: &str,
        value: Option<&str>,
        pin_parent: impl FnOnce(&Path) -> io::Result<Directory>,
        mut sync: impl FnMut(&File) -> io::Result<()>,
    ) -> Result<(), SecretError> {
        check_name(name)?;
        let path = store_path(&self.dir)?;
        let exists = check_entry(&path, true)?;
        let parent_path = parent_directory(&path);
        let child = path.file_name();
        if !exists {
            if value.is_none() {
                return flushing(&mut sync, |mut sync| {
                    confirm_missing_store(&path, &mut sync)
                });
            }
            flushing(&mut sync, |mut sync| prepare_parent(&path, &mut sync))?;
        }
        let parent = parent_path.map(pin_parent).transpose()?;
        if !exists {
            let parent = parent.as_ref().ok_or_else(missing_parent)?;
            let writable = reopen_writable(parent)?;
            parent.create_child(child.ok_or_else(missing_parent)?)?;
            flushing(&mut sync, |sync| sync(writable.borrow().file()))?;
        }
        #[cfg(unix)]
        let (directory, missing_key) = Directory::open_private(
            parent.as_ref(),
            child.unwrap_or(path.as_os_str()),
            value.is_none().then_some(name),
        )?;
        #[cfg(not(unix))]
        let directory = Directory::open(&path)?;
        let confirm = |sync: &mut _| {
            if let Some((parent, parent_path)) = parent.as_ref().zip(parent_path) {
                let identity = file_identity(directory.file())?;
                let attachment = file_identity(parent.file())?;
                directory.check_attachment(&path, identity, attachment)?;
                confirm_ancestry(parent_path, parent, sync)?;
                directory.check_attachment(&path, identity, attachment)?;
            }
            Ok(())
        };
        #[cfg(unix)]
        if missing_key {
            sync(directory.file()).map_err(durability_unknown)?;
            return confirm(&mut sync).map_err(durability_unknown);
        }
        confirm(&mut sync)?;
        write_file(
            &directory,
            name,
            value,
            || open_staging_file(&directory, name),
            |stage| directory.remove(stage),
            File::sync_all,
            |_| Ok(true),
        )?;
        confirm(&mut sync).map_err(durability_unknown)
    }
}

/// Every read, write and OAuth store takes its path here, so a path other than a root that
/// does not end in the store's name (`existing/..`, `link/sub/..`) is refused before anything
/// opens it.
fn store_path(dir: &Path) -> io::Result<PathBuf> {
    let path: PathBuf = std::path::absolute(dir)?.components().collect();
    if dir.components().next_back() == Some(std::path::Component::ParentDir) {
        return Err(io::Error::other("secret storage requires a directory name"));
    }
    path.parent().map(|_| child_name(&path)).transpose()?;
    Ok(path)
}

fn check_entry(path: &Path, directory: bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
        Ok(meta) if (directory && meta.is_dir()) || (!directory && meta.is_file()) => Ok(true),
        Ok(_) => Err(io::Error::other(
            "secret storage requires a directory or regular file at the expected path",
        )),
    }
}

fn create_private_dir(
    dir: &Path,
    sync: &mut impl FnMut(&File) -> io::Result<()>,
) -> io::Result<bool> {
    let name = child_name(dir)?;
    if check_entry(dir, true)? {
        return Ok(false);
    }
    let parent = open_parent(prepare_parent(dir, sync)?)?;
    // A directory that would gain an entry it cannot flush is refused before it gains one.
    let writable = reopen_writable(&parent)?;
    parent.create_child(name)?;
    sync(writable.borrow().file())?;
    Ok(true)
}

/// Returns `dir`'s parent, creating it if missing.
fn prepare_parent<'a>(
    dir: &'a Path,
    sync: &mut impl FnMut(&File) -> io::Result<()>,
) -> io::Result<&'a Path> {
    let parent = parent_directory(dir).ok_or_else(missing_parent)?;
    let exists = match fs::metadata(parent) {
        Ok(metadata) if metadata.is_dir() => true,
        Ok(_) => return Err(missing_parent()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    let created = !exists && create_private_dir(parent, sync)?;
    if !created {
        // A concurrent creator may have stopped before confirming this base.
        sync_existing_parent(parent, sync)?;
    }
    Ok(parent)
}

fn missing_parent() -> io::Error {
    io::Error::other("secret storage requires a parent directory")
}

fn open_parent(path: &Path) -> io::Result<Directory> {
    #[cfg(any(unix, windows))]
    return Directory::open_ancestor(path);
    #[cfg(not(any(unix, windows)))]
    Directory::open(path)
}

fn confirm_missing_store(
    path: &Path,
    sync: &mut impl FnMut(&File) -> io::Result<()>,
) -> io::Result<()> {
    let mut ancestors = path.ancestors().skip(1).take_while(|path| path.has_root());
    let (nearest, directory) = loop {
        let ancestor = ancestors.next().ok_or_else(missing_parent)?;
        match open_parent(ancestor) {
            Ok(directory) => break (ancestor, directory),
            Err(error)
                if error.kind() == io::ErrorKind::NotFound && !check_entry(ancestor, true)? => {}
            Err(error) => return Err(error),
        }
    };
    confirm_ancestry(nearest, &directory, sync)?;
    if check_entry(path, true)? {
        return Err(directory::moved());
    }
    Ok(())
}

fn confirm_ancestry(
    path: &Path,
    directory: &Directory,
    sync: &mut impl FnMut(&File) -> io::Result<()>,
) -> io::Result<()> {
    let canonical = path.canonicalize()?;
    let identity = file_identity(directory.file())?;
    if path_identity(&canonical)? != identity {
        return Err(directory::moved());
    }
    #[cfg(unix)]
    let traversal = (path != canonical)
        .then(|| symlink_traversal(path, &canonical))
        .transpose()?;
    sync_ancestry(&canonical, directory, sync)?;
    #[cfg(unix)]
    if let Some(trace) = traversal {
        // The link and each component traversed before a parent step depend on their containing paths.
        let mut synced: std::collections::BTreeSet<_> = canonical.ancestors().collect();
        let entries = trace
            .links
            .iter()
            .map(|(link, _, _)| link)
            .chain(trace.detours.iter().map(|(detour, _)| detour));
        for entry in entries {
            for ancestor in entry.ancestors().skip(1) {
                if synced.insert(ancestor) {
                    sync(open_parent(ancestor)?.file())?;
                }
            }
        }
        if symlink_traversal(path, &canonical)? != trace {
            return Err(directory::moved());
        }
    }
    #[cfg(not(any(unix, windows)))]
    if path != canonical {
        for ancestor in path.ancestors().skip(1).take_while(|path| path.has_root()) {
            sync(open_parent(ancestor)?.file())?;
        }
    }
    if path.canonicalize()? != canonical || path_identity(&canonical)? != identity {
        return Err(directory::moved());
    }
    Ok(())
}

fn sync_ancestry(
    path: &Path,
    directory: &Directory,
    sync: &mut impl FnMut(&File) -> io::Result<()>,
) -> io::Result<()> {
    sync_directory(directory, sync)?;
    let mut child_path = path;
    let mut child = None;
    for ancestor in path.ancestors().skip(1).take_while(|path| path.has_root()) {
        let parent = open_parent(ancestor)?;
        let current = child.as_ref().unwrap_or(directory);
        current.check_attachment(
            child_path,
            file_identity(current.file())?,
            file_identity(parent.file())?,
        )?;
        // Windows flushes need write access, which volume and profile roots withhold; each
        // directory this backend creates or builds on flushes its own parent instead.
        #[cfg(not(windows))]
        sync(parent.file())?;
        child = Some(parent);
        child_path = ancestor;
    }
    Ok(())
}

#[cfg(unix)]
#[derive(Default, PartialEq, Eq)]
struct SymlinkTraversal {
    links: Vec<(PathBuf, PathBuf, FileIdentity)>,
    detours: Vec<(PathBuf, FileIdentity)>,
}

#[cfg(unix)]
fn symlink_traversal(path: &Path, canonical: &Path) -> io::Result<SymlinkTraversal> {
    use std::path::Component;

    let mut trace = SymlinkTraversal::default();
    let mut remaining = path.to_owned();
    let mut resolved = PathBuf::new();
    'resolve: loop {
        let mut components = remaining.components();
        while let Some(component) = components.next() {
            match component {
                Component::ParentDir => {
                    if resolved.parent().is_some() {
                        trace
                            .detours
                            .push((resolved.clone(), path_identity(&resolved)?));
                        resolved.pop();
                    }
                }
                Component::Normal(name) => {
                    let next = resolved.join(name);
                    let metadata = fs::symlink_metadata(&next)?;
                    if !metadata.is_symlink() {
                        resolved = next;
                        continue;
                    }
                    if trace.links.len() == 40 {
                        return Err(io::Error::other("shorten the secret store's symlink chain"));
                    }
                    let target = fs::read_link(&next)?;
                    if target.is_absolute() {
                        resolved.clear();
                    }
                    remaining = target.join(components.as_path());
                    trace.links.push((next, target, unix_identity(&metadata)));
                    continue 'resolve;
                }
                Component::CurDir => {}
                _ => resolved.push(component),
            }
        }
        break;
    }
    if resolved != canonical {
        return Err(directory::moved());
    }
    Ok(trace)
}

fn child_name(dir: &Path) -> io::Result<&std::ffi::OsStr> {
    dir.file_name()
        .filter(|name| *name != "..")
        .ok_or_else(|| io::Error::other("secret storage requires a directory name"))
}

fn parent_directory(dir: &Path) -> Option<&Path> {
    dir.parent().map(|parent| {
        if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        }
    })
}

fn sync_existing_parent(
    dir: &Path,
    sync: &mut impl FnMut(&File) -> io::Result<()>,
) -> io::Result<()> {
    if let Some(parent) = parent_directory(dir) {
        sync_directory(&open_parent(parent)?, sync)?;
    }
    Ok(())
}

fn sync_directory(
    directory: &Directory,
    sync: &mut impl FnMut(&File) -> io::Result<()>,
) -> io::Result<()> {
    flush_writable(reopen_writable(directory), sync)
}

/// Reopens `directory` for writing, which Windows requires to flush it.
fn reopen_writable(directory: &Directory) -> io::Result<impl Borrow<Directory> + '_> {
    #[cfg(windows)]
    return directory.flushable();
    #[cfg(all(unix, test))]
    return tests::reopen(directory);
    #[cfg(not(any(windows, all(unix, test))))]
    Ok(directory)
}

/// Flushes a directory this call only builds on. Volume and profile roots refuse its
/// writable reopen; it then goes unflushed, as the ancestors above it do.
fn flush_writable(
    writable: io::Result<impl Borrow<Directory>>,
    sync: &mut impl FnMut(&File) -> io::Result<()>,
) -> io::Result<()> {
    match writable {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Ok(()),
        writable => sync(writable?.borrow().file()),
    }
}

/// A flush that failed or could not start.
#[derive(Debug)]
struct Unflushed(io::Error);

impl std::fmt::Display for Unflushed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for Unflushed {}

fn unflushed(error: io::Error) -> io::Error {
    io::Error::new(error.kind(), Unflushed(error))
}

/// Reports a failed flush as unknown durability and any other failure as definite.
fn flushing<T>(
    sync: &mut impl FnMut(&File) -> io::Result<()>,
    step: impl FnOnce(&mut dyn FnMut(&File) -> io::Result<()>) -> io::Result<T>,
) -> Result<T, SecretError> {
    step(&mut |file| sync(file).map_err(unflushed)).map_err(|error| {
        if error.get_ref().is_some_and(|error| error.is::<Unflushed>()) {
            durability_unknown(error)
        } else {
            error.into()
        }
    })
}

#[cfg(any(all(unix, test), not(any(unix, windows))))]
fn open_directory(dir: &Path) -> io::Result<File> {
    File::open(dir)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileIdentity {
    device: u64,
    index: u64,
}

#[cfg(unix)]
fn file_identity(file: &File) -> io::Result<FileIdentity> {
    Ok(unix_identity(&file.metadata()?))
}

#[cfg(unix)]
fn unix_identity(metadata: &fs::Metadata) -> FileIdentity {
    use std::os::unix::fs::MetadataExt;
    FileIdentity {
        device: metadata.dev(),
        index: metadata.ino(),
    }
}

#[cfg(unix)]
fn path_identity(path: &Path) -> io::Result<FileIdentity> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() {
        return Err(io::Error::other("secret storage requires a directory"));
    }
    Ok(unix_identity(&metadata))
}

#[cfg(windows)]
fn open_directory_identity(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    };
    let file = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_dir() || metadata.is_symlink() {
        return Err(io::Error::other("secret storage requires a directory"));
    }
    Ok(file)
}

#[cfg(windows)]
fn path_identity(path: &Path) -> io::Result<FileIdentity> {
    file_identity(&open_directory_identity(path)?)
}

#[cfg(windows)]
fn file_identity(file: &File) -> io::Result<FileIdentity> {
    let info = windows_file_info(file)?;
    Ok(FileIdentity {
        device: info.dwVolumeSerialNumber.into(),
        index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    })
}

#[cfg(windows)]
fn windows_file_info(
    file: &File,
) -> io::Result<windows_sys::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION> {
    use std::{mem::MaybeUninit, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::GetFileInformationByHandle;
    let mut info = MaybeUninit::uninit();
    // The OS writes the structure when the call succeeds.
    let success = unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) };
    if success == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { info.assume_init() })
}

#[cfg(not(any(unix, windows)))]
fn file_identity(_: &File) -> io::Result<FileIdentity> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "file identity is unavailable",
    ))
}

#[cfg(not(any(unix, windows)))]
fn path_identity(path: &Path) -> io::Result<FileIdentity> {
    file_identity(&open_directory(path)?)
}

fn confirm_directory(directory: &File) -> Result<(), SecretError> {
    directory.sync_all().map_err(durability_unknown)
}

fn durability_unknown(error: io::Error) -> SecretError {
    SecretError::DurabilityUnknown(error.to_string())
}

#[cfg(any(not(unix), test))]
fn read_file(path: &Path) -> io::Result<Option<String>> {
    if !check_entry(path, false)? {
        return Ok(None);
    }
    fs::read_to_string(path).map(Some)
}

#[cfg(not(unix))]
fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn write_file<S: AsRef<str>>(
    directory: &Directory,
    name: &str,
    value: Option<&str>,
    open_stage: impl FnOnce() -> io::Result<(S, File)>,
    discard_stage: impl FnOnce(&str) -> io::Result<()>,
    mut sync: impl FnMut(&File) -> io::Result<()>,
    permit: impl FnOnce(Option<(&str, &File)>) -> io::Result<bool>,
) -> Result<bool, SecretError> {
    if let Some(value) = value {
        let (temp, mut file) = open_stage()?;
        let installed: io::Result<_> = (|| {
            file.write_all(value.as_bytes())?;
            sync(&file)?;
            if !permit(Some((temp.as_ref(), &file)))? {
                return Ok(false);
            }
            #[cfg(not(unix))]
            drop(file);
            directory.install(temp.as_ref(), name)?;
            Ok(true)
        })();
        if !matches!(installed, Ok(true)) {
            let cleanup = discard_stage(temp.as_ref()).and_then(|()| sync(directory.file()));
            if matches!(installed, Ok(false)) {
                return Ok(false);
            }
            cleanup?;
            return Ok(installed?);
        }
    } else {
        if !permit(None)? {
            return Ok(false);
        }
        directory.remove(name)?;
    }
    // Even an already-absent entry may be an unlink whose sync failed.
    confirm_directory(directory.file()).map(|()| true)
}

fn open_staging_file(dir: &Directory, name: &str) -> io::Result<(String, File)> {
    for suffix in 0..64 {
        let stage = format!(".tmp~{name}.{}.{suffix}", std::process::id());
        match dir.open_stage(&stage) {
            Ok(file) => return Ok((stage, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other(
        "remove abandoned secret staging files before retrying",
    ))
}

#[cfg(test)]
mod tests;
