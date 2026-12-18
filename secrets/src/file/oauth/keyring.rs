//! Secret Service keeps the records. The local directory supplies exclusion only.
use super::*;
use std::os::unix::fs::MetadataExt;

pub(crate) struct KeyringLocks(OAuthFileStore);

pub(crate) struct KeyringGuard<'a>(FileLease<'a>);

impl KeyringLocks {
    pub(crate) fn new(root: &Path) -> Result<Self, SecretError> {
        OAuthFileStore::coordination(root.join("locks")).map(Self)
    }

    pub(crate) fn hold(&self, deadline: Instant) -> Result<KeyringGuard<'_>, SecretError> {
        self.hold_with(deadline, File::sync_all)
    }

    pub(super) fn hold_with(
        &self,
        deadline: Instant,
        sync: impl FnMut(&File) -> io::Result<()>,
    ) -> Result<KeyringGuard<'_>, SecretError> {
        self.0
            .lease_until(Purpose::Keyring, deadline, lock_file, Directory::open, sync)
            .map(KeyringGuard)
    }

    pub(crate) fn try_flight(&self, name: &str) -> Result<Flight, SecretError> {
        self.0.try_flight(name)
    }
}

impl KeyringGuard<'_> {
    pub(crate) fn confirm_durability(&self) -> Result<(), SecretError> {
        self.0.confirm_durability()
    }
}

/// Keep the marker inode allocated across acquisitions. Times can force a full
/// recovery but never establish identity or authorize access.
pub(super) struct Ready {
    marker: File,
    changed: [(i64, i64); 3],
}

fn changes(
    parent: &Directory,
    directory: &Directory,
    marker: &File,
) -> io::Result<[(i64, i64); 3]> {
    fn stamp(file: &File) -> io::Result<(i64, i64)> {
        let meta = file.metadata()?;
        Ok((meta.ctime(), meta.ctime_nsec()))
    }
    Ok([
        stamp(parent.file())?,
        stamp(directory.file())?,
        stamp(marker)?,
    ])
}

impl Ready {
    pub(super) fn new(
        parent: &Directory,
        directory: &Directory,
        marker: &File,
    ) -> io::Result<Self> {
        Ok(Self {
            marker: marker.try_clone()?,
            changed: changes(parent, directory, marker)?,
        })
    }

    pub(super) fn matches(
        &self,
        parent: &Directory,
        directory: &Directory,
        binding: &[u8],
    ) -> io::Result<bool> {
        Ok(self.changed == changes(parent, directory, &self.marker)?
            && !directory.contains(LEASE_STAGE)?
            && !directory.contains(STAGING_FILE)?
            && directory
                .check_marker(LEASE_FILE, &self.marker, binding)
                .is_ok())
    }
}
