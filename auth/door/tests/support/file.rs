//! A credential store in a directory, as two handles or two processes open it: records are
//! files, the lease is an exclusive lock on a file each lease opens anew, so two handles
//! opened independently over one directory exclude each other as two processes would, and a
//! marker file locks the store for every handle.
use exact_secrets::{CredentialLease, Flight, LeasedBackend, SecretError, TypedBackend};
use std::fs::{self, File, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LEASE_WAIT: Duration = Duration::from_secs(2);

/// One handle over a credential directory.
pub struct FileStore {
    dir: PathBuf,
}

impl FileStore {
    /// Open a handle over `dir`, which other handles may hold too.
    pub fn open(dir: &Path) -> Self {
        for part in ["oauth", "typed"] {
            fs::create_dir_all(dir.join(part)).unwrap();
        }
        let dir = dir.to_owned();
        Self { dir }
    }

    /// Lock the store, or unlock it, for every handle over its directory.
    pub fn set_locked(&self, locked: bool) {
        let marker = self.dir.join("locked");
        match locked {
            true => fs::write(marker, b"").unwrap(),
            false => fs::remove_file(marker).or_else(absent).unwrap(),
        }
    }

    fn unlocked(&self) -> Result<(), SecretError> {
        match self.dir.join("locked").exists() {
            true => Err(SecretError::UnavailableBeforeFirstUnlock("locked".into())),
            false => Ok(()),
        }
    }

    fn read(&self, part: &str, name: &str) -> Result<Option<String>, SecretError> {
        self.unlocked()?;
        match fs::read_to_string(self.dir.join(part).join(name)) {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn write(&self, part: &str, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        self.unlocked()?;
        let path = self.dir.join(part).join(name);
        match value {
            Some(value) => fs::write(path, value)?,
            None => fs::remove_file(path).or_else(absent)?,
        }
        Ok(())
    }

    /// Take the lease as another process would and hold it until the file is dropped.
    pub fn hold(&self) -> File {
        let lock = self.lock_file().unwrap();
        lock.try_lock().expect("the lease is free");
        lock
    }

    fn lock_file(&self) -> std::io::Result<File> {
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.dir.join("lease"))
    }

    /// The lease, waiting `wait` for another holder's.
    pub fn lease_within(&self, wait: Duration) -> Result<FileLease<'_>, SecretError> {
        let lock = self.lock_file()?;
        let deadline = Instant::now() + wait;
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(FileLease { store: self, lock }),
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(TryLockError::WouldBlock) => return Err(SecretError::Busy),
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
    }
}

fn absent(error: std::io::Error) -> std::io::Result<()> {
    match error.kind() {
        ErrorKind::NotFound => Ok(()),
        _ => Err(error),
    }
}

impl TypedBackend for FileStore {
    fn read_typed(&self, name: &str) -> Result<Option<String>, SecretError> {
        self.read("typed", name)
    }

    fn write_typed(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        self.write("typed", name, value)
    }
}

impl LeasedBackend for FileStore {
    fn lease(&self) -> Result<impl CredentialLease + '_, SecretError> {
        self.lease_within(LEASE_WAIT)
    }

    fn try_lease(&self) -> Result<impl CredentialLease + '_, SecretError> {
        self.lease_within(Duration::ZERO)
    }

    /// An exclusive lock on the flight's own file, which closing the file lets go.
    fn try_flight(&self, name: &str) -> Result<Flight, SecretError> {
        let path = self.dir.join(format!("flight-{name}"));
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        match lock.try_lock() {
            Ok(()) => Ok(Flight::new(lock)),
            Err(TryLockError::WouldBlock) => Err(SecretError::Busy),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }
}

/// A credential lease on one store directory.
pub struct FileLease<'a> {
    store: &'a FileStore,
    pub lock: File,
}

impl Drop for FileLease<'_> {
    fn drop(&mut self) {
        // A compiler starting on another thread can inherit the file until exec.
        self.lock.unlock().unwrap();
    }
}

impl CredentialLease for FileLease<'_> {
    fn read_credential(&self, name: &str) -> Result<Option<String>, SecretError> {
        self.store.read("oauth", name)
    }

    fn write_credential(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        self.store.write("oauth", name, value)
    }

    fn write_credential_if(
        &self,
        name: &str,
        value: Option<&str>,
        permit: &mut dyn FnMut() -> bool,
    ) -> Result<bool, SecretError> {
        self.store.unlocked()?;
        if !permit() {
            return Ok(false);
        }
        self.write_credential(name, value).map(|()| true)
    }

    fn confirm_durability(&self) -> Result<(), SecretError> {
        Ok(())
    }
}
