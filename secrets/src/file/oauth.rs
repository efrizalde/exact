use super::directory::{moved, Directory};
use super::{
    check_entry, confirm_ancestry, create_private_dir, file_identity, open_parent, write_file,
    FileIdentity, LoggedFileBackend,
};
use crate::{
    check_name, lock_store, wait_for_lease, CredentialLease, Flight, LeasedBackend, SecretError,
    TypedBackend, LEASE_WAIT,
};
use std::cell::Cell;
#[cfg(not(unix))]
use std::fs;
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

#[cfg(all(target_os = "linux", feature = "linux-service"))]
pub(crate) mod keyring;

const OAUTH_DIR: &str = ".oauth~";
const LEASE_FILE: &str = ".lease~";
const LEASE_STAGE: &str = ".lease-next~";
const STAGING_FILE: &str = ".staging~";
/// A flight's lock file, in the store's root beside the credential directory: no secret's
/// name holds a `~`.
const FLIGHT_FILE: [&str; 2] = [".flight-", "~"];

/// Opt-in file store for OAuth credentials. Clones share exclusion and the directory pin.
#[derive(Clone)]
pub struct OAuthFileStore {
    backend: LoggedFileBackend,
    pin: Arc<Mutex<Option<DirectoryPin>>>,
}

struct DirectoryPin {
    identity: FileIdentity,
    // Keep the identity allocated with a descriptor independent of the lease lock.
    _directory: File,
    #[cfg(all(target_os = "linux", feature = "linux-service"))]
    ready: Option<keyring::Ready>,
}

enum Purpose {
    Credentials,
    #[cfg(all(target_os = "linux", feature = "linux-service"))]
    Keyring,
}

impl LoggedFileBackend {
    #[cfg(not(any(windows, target_vendor = "apple", target_os = "android")))]
    pub fn oauth_store(&self) -> Result<OAuthFileStore, SecretError> {
        self.file_oauth_store()
    }

    #[cfg(any(
        all(unix, test),
        not(any(windows, target_vendor = "apple", target_os = "android"))
    ))]
    pub(super) fn file_oauth_store(&self) -> Result<OAuthFileStore, SecretError> {
        Ok(OAuthFileStore {
            backend: Self {
                dir: super::store_path(&self.dir)?,
                ..self.clone()
            },
            pin: Arc::default(),
        })
    }

    #[cfg(windows)]
    pub fn oauth_store(&self) -> Result<OAuthFileStore, SecretError> {
        Err(SecretError::Unavailable(
            "file OAuth cannot verify Windows directory ACL isolation; use Credential Manager"
                .into(),
        ))
    }
    #[cfg(any(target_vendor = "apple", target_os = "android"))]
    pub fn oauth_store(&self) -> Result<OAuthFileStore, SecretError> {
        Err(SecretError::Unavailable(
            "OAuth requires a leased device-only Keychain or Keystore backend".into(),
        ))
    }
}

impl OAuthFileStore {
    fn lease_with(
        &self,
        lock_file: impl FnOnce(&File, Instant) -> Result<(), SecretError>,
        open_root: impl FnOnce(&Path) -> io::Result<Directory>,
        sync: impl FnMut(&File) -> io::Result<()>,
    ) -> Result<FileLease<'_>, SecretError> {
        let deadline = Instant::now() + LEASE_WAIT;
        self.lease_until(Purpose::Credentials, deadline, lock_file, open_root, sync)
    }

    /// The lease, waiting for another holder's until `deadline`.
    fn lease_until(
        &self,
        purpose: Purpose,
        deadline: Instant,
        lock_file: impl FnOnce(&File, Instant) -> Result<(), SecretError>,
        open_root: impl FnOnce(&Path) -> io::Result<Directory>,
        mut sync: impl FnMut(&File) -> io::Result<()>,
    ) -> Result<FileLease<'_>, SecretError> {
        let mut pin = lock_store(&self.pin, deadline)?;
        let root = &self.backend.dir;
        let path = root.join(OAUTH_DIR);
        check_entry(root, true)?;
        let exists = check_entry(&path, true)?;
        if !exists {
            if pin.is_some() {
                return Err(moved().into());
            }
            create_private_dir(root, &mut sync)?;
        }
        let parent = open_root(root)?;
        #[cfg(unix)]
        parent.check_credential_parent(OAUTH_DIR.as_ref())?;
        let canonical_root = root.canonicalize()?;
        if !exists {
            if let Some(containing) = canonical_root.parent() {
                open_parent(containing)?;
            }
            #[cfg(not(unix))]
            parent.create_child(OAUTH_DIR.as_ref())?;
        }
        #[cfg(unix)]
        let directory = parent.open_credentials(
            OAUTH_DIR.as_ref(),
            pin.as_ref().map(|pin| pin.identity),
            |file| self::lock_file(file, deadline),
        )?;
        #[cfg(not(unix))]
        let directory = Directory::open(&path)?;
        let identity = file_identity(directory.file())?;
        if pin.as_ref().is_some_and(|pin| pin.identity != identity) {
            return Err(moved().into());
        }
        #[cfg(unix)]
        {
            lock_file(directory.file(), deadline)?;
            parent.check_credential_parent(OAUTH_DIR.as_ref())?;
            directory.check_credential_directory(&parent)?;
        }
        let attachment = file_identity(parent.file())?;
        let binding = format!(
            "2 {} {} {} {}\n",
            identity.device, identity.index, attachment.device, attachment.index
        );
        #[cfg(unix)]
        let marker = directory.open_bound_marker(LEASE_FILE, binding.as_bytes(), LEASE_STAGE)?;
        #[cfg(not(unix))]
        let marker = directory.open_marker(LEASE_FILE)?;
        #[cfg(not(unix))]
        lock_file(&marker, deadline)?;

        let mut binding = binding.into_bytes();
        binding.extend_from_slice(canonical_root.as_os_str().as_encoded_bytes());
        #[cfg(not(unix))]
        let marker = Some(marker);

        directory.check_attachment(&path, identity, attachment)?;
        let reuse = match purpose {
            Purpose::Credentials => false,
            #[cfg(all(target_os = "linux", feature = "linux-service"))]
            Purpose::Keyring => match pin.as_ref().and_then(|p| p.ready.as_ref()) {
                Some(ready) => ready.matches(&parent, &directory, &binding)?,
                None => false,
            },
        };
        if reuse {
            // Verify every attachment, including links followed on the way to the lock.
            confirm_ancestry(root, &parent, &mut |_| Ok(()))?;
        } else {
            // An interrupted recovery can leave a matching marker and no visible stage.
            #[cfg(all(target_os = "linux", feature = "linux-service"))]
            if let Some(pin) = pin.as_mut() {
                pin.ready = None;
            }
            confirm_ancestry(root, &parent, &mut sync)?;
        }
        if root.canonicalize()? != canonical_root {
            return Err(moved().into());
        }
        directory.check_attachment(&path, identity, attachment)?;
        let marker = if reuse {
            marker.ok_or_else(moved)?
        } else {
            let marker = record_attachment(&directory, marker, &binding, &mut sync)?;
            // Even when the stage is absent, a previous unlink may be unconfirmed.
            directory.remove(STAGING_FILE)?;
            sync(directory.file())
                .map_err(|error| SecretError::DurabilityUnknown(error.to_string()))?;
            marker
        };
        #[cfg(unix)]
        directory.check_marker(LEASE_FILE, &marker, &binding)?;
        if pin.is_none() {
            *pin = Some(DirectoryPin {
                identity,
                _directory: directory.pin()?,
                #[cfg(all(target_os = "linux", feature = "linux-service"))]
                ready: None,
            });
        }
        #[cfg(all(target_os = "linux", feature = "linux-service"))]
        if let (Purpose::Keyring, false, Some(pin)) = (purpose, reuse, pin.as_mut()) {
            pin.ready = Some(keyring::Ready::new(&parent, &directory, &marker)?);
        }
        Ok(FileLease {
            directory,
            parent,
            root,
            canonical_root,
            identity,
            attachment,
            discard_pending: Cell::new(false),
            marker,
            #[cfg(unix)]
            binding,
            _pin: pin,
        })
    }
}

fn record_attachment(
    directory: &Directory,
    mut marker: Option<File>,
    expected: &[u8],
    sync: &mut impl FnMut(&File) -> io::Result<()>,
) -> io::Result<File> {
    directory.remove(LEASE_STAGE)?;
    if let Some(mut opened) = marker.take() {
        #[cfg(windows)]
        if super::windows_file_info(&opened)?.nNumberOfLinks != 1 {
            return Err(io::Error::other(
                "the credential marker requires a single link",
            ));
        }
        opened.rewind()?;
        let mut previous = Vec::new();
        (&opened)
            .take(expected.len() as u64 + 1)
            .read_to_end(&mut previous)?;
        if previous == expected {
            return Ok(opened);
        }
        marker = Some(opened);
    }
    let mut stage = directory.open_credential_stage(LEASE_STAGE)?;
    stage.write_all(expected)?;
    sync(&stage)?;
    #[cfg(unix)]
    {
        directory.check_credential_stage(LEASE_STAGE, &stage)?;
        if let Some(marker) = &marker {
            directory.check_credential_stage(LEASE_FILE, marker)?;
        }
    }
    drop(marker);
    directory.install(LEASE_STAGE, LEASE_FILE)?;
    Ok(stage)
}

impl TypedBackend for OAuthFileStore {
    fn read_typed(&self, name: &str) -> Result<Option<String>, SecretError> {
        self.backend.read_typed(name)
    }

    fn write_typed(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        self.backend.write_typed(name, value)
    }
}

impl LeasedBackend for OAuthFileStore {
    fn lease(&self) -> Result<impl CredentialLease + '_, SecretError> {
        self.lease_with(lock_file, Directory::open, File::sync_all)
    }

    fn try_lease(&self) -> Result<impl CredentialLease + '_, SecretError> {
        self.lease_until(
            Purpose::Credentials,
            Instant::now(),
            lock_file,
            Directory::open,
            File::sync_all,
        )
    }

    /// An exclusive lock on the flight's own verified file inside the pinned store root,
    /// taken once: the platform lets it go with the file, or with its process. Superseded
    /// revision flight files (`*.r<rev>~`) for the same binding are pruned while unlocked.
    fn try_flight(&self, name: &str) -> Result<Flight, SecretError> {
        check_name(name)?;
        let root = &self.backend.dir;
        if !check_entry(root, true)? {
            create_private_dir(root, &mut File::sync_all)?;
        }
        let parent = Directory::open(root)?;
        #[cfg(unix)]
        parent.check_credential_parent(OAUTH_DIR.as_ref())?;
        let [prefix, suffix] = FLIGHT_FILE;
        let file_name = format!("{prefix}{name}{suffix}");
        let file = parent.open_flight_marker(&file_name)?;
        lock_file(&file, Instant::now())?;
        // Re-verify the opened inode is still linked at `file_name` inside the pinned root
        // so concurrent cleanup of another holder cannot split the lock across two inodes.
        #[cfg(unix)]
        {
            let reopened = parent.open_flight_marker(&file_name)?;
            if file_identity(&reopened)? != file_identity(&file)? {
                return Err(SecretError::Busy);
            }
        }
        prune_superseded_flights(&parent, name);
        Ok(Flight::new(file))
    }
}

/// Remove unlocked superseded revision flight files (`.flight-<binding>.r<older>~`)
/// so repeated sign-ins do not accumulate stale `.flight-*` entries unboundedly.
fn prune_superseded_flights(parent: &Directory, current_name: &str) {
    let Some((binding_prefix, rev_str)) = current_name.rsplit_once(".r") else {
        return;
    };
    let Ok(current_rev) = rev_str.parse::<u64>() else {
        return;
    };
    let [prefix, suffix] = FLIGHT_FILE;
    let family_prefix = format!("{prefix}{binding_prefix}.r");
    let Ok(entries) = parent.list_prefixed_entries(&family_prefix, suffix) else {
        return;
    };
    for entry in entries {
        let Some(middle) = entry
            .strip_prefix(&family_prefix)
            .and_then(|s| s.strip_suffix(suffix))
        else {
            continue;
        };
        let Ok(rev) = middle.parse::<u64>() else {
            continue;
        };
        if rev >= current_rev {
            continue;
        }
        // Only delete an older flight file if nobody holds its lock right now.
        if let Ok(candidate) = parent.open_flight_marker(&entry) {
            if lock_file(&candidate, Instant::now()).is_ok() {
                let _ = parent.remove_if_same(&entry, &candidate);
            }
        }
    }
}

#[cfg(unix)]
fn lock_file(file: &File, deadline: Instant) -> Result<(), SecretError> {
    use rustix::fs::{flock, FlockOperation};
    use rustix::io::Errno;
    wait_for_lease(deadline, || {
        match flock(file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(Some(())),
            Err(Errno::WOULDBLOCK) => Ok(None),
            Err(error) => Err(io::Error::from(error).into()),
        }
    })
}

#[cfg(not(unix))]
fn lock_file(file: &File, deadline: Instant) -> Result<(), SecretError> {
    wait_for_lease(deadline, || match file.try_lock() {
        Ok(()) => Ok(Some(())),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => Err(error.into()),
    })
}

struct FileLease<'a> {
    directory: Directory,
    parent: Directory,
    root: &'a Path,
    canonical_root: std::path::PathBuf,
    identity: FileIdentity,
    attachment: FileIdentity,
    discard_pending: Cell<bool>,
    #[cfg_attr(not(unix), allow(dead_code))]
    marker: File,
    #[cfg(unix)]
    binding: Vec<u8>,
    _pin: MutexGuard<'a, Option<DirectoryPin>>,
}

impl FileLease<'_> {
    fn check_scope(&self) -> io::Result<()> {
        #[cfg(unix)]
        {
            self.parent.check_credential_parent(OAUTH_DIR.as_ref())?;
            self.directory.check_credential_directory(&self.parent)?;
        }
        Ok(())
    }

    fn check_attachment(&self) -> io::Result<()> {
        self.directory.check_attachment(
            &self.root.join(OAUTH_DIR),
            self.identity,
            self.attachment,
        )?;
        if self.root.canonicalize()? != self.canonical_root {
            return Err(moved());
        }
        #[cfg(unix)]
        self.directory
            .check_marker(LEASE_FILE, &self.marker, &self.binding)?;
        Ok(())
    }

    fn confirm_attachment(&self, sync: &mut impl FnMut(&File) -> io::Result<()>) -> io::Result<()> {
        self.check_scope()?;
        self.check_attachment()?;
        confirm_ancestry(self.root, &self.parent, sync)?;
        self.check_attachment()
    }

    fn write_with_discard(
        &self,
        name: &str,
        value: Option<&str>,
        permit: &mut dyn FnMut() -> bool,
        discard: impl FnOnce(&str) -> io::Result<()>,
        mut sync_ancestry: impl FnMut(&File) -> io::Result<()>,
    ) -> Result<bool, SecretError> {
        check_name(name)?;
        self.check_scope()?;
        self.check_attachment()?;
        let installed = write_file(
            &self.directory,
            name,
            value,
            || {
                if self.discard_pending.get() {
                    self.directory.remove(STAGING_FILE)?;
                    self.discard_pending.set(false);
                }
                Ok((
                    STAGING_FILE,
                    self.directory.open_credential_stage(STAGING_FILE)?,
                ))
            },
            |stage| discard(stage).inspect_err(|_| self.discard_pending.set(true)),
            File::sync_all,
            |stage| {
                self.confirm_attachment(&mut sync_ancestry)?;
                if !permit() {
                    return Ok(false);
                }
                self.check_scope()?;
                self.check_attachment()?;
                #[cfg(unix)]
                if let Some((name, file)) = stage {
                    self.directory.check_credential_stage(name, file)?;
                }
                #[cfg(not(unix))]
                let _ = stage;
                Ok(true)
            },
        )?;
        if installed {
            self.confirm_attachment(&mut sync_ancestry)
                .map_err(|error| SecretError::DurabilityUnknown(error.to_string()))?;
        }
        Ok(installed)
    }
}

impl CredentialLease for FileLease<'_> {
    fn read_credential(&self, name: &str) -> Result<Option<String>, SecretError> {
        check_name(name)?;
        self.check_scope()?;
        Ok(self.directory.read_credential(name)?)
    }

    fn write_credential(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        self.write_credential_if(name, value, &mut || true)
            .map(|_| ())
    }

    fn write_credential_if(
        &self,
        name: &str,
        value: Option<&str>,
        permit: &mut dyn FnMut() -> bool,
    ) -> Result<bool, SecretError> {
        self.write_with_discard(
            name,
            value,
            permit,
            |stage| self.directory.remove(stage),
            File::sync_all,
        )
    }

    fn confirm_durability(&self) -> Result<(), SecretError> {
        self.confirm_attachment(&mut File::sync_all)?;
        super::confirm_directory(self.directory.file())
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, target_os = "linux", feature = "linux-service"))]
mod keyring_tests;
