use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::Path;

#[cfg(not(unix))]
use super::file_identity;
use super::{path_identity, FileIdentity};

pub(super) fn moved() -> io::Error {
    io::Error::other("the secret store directory moved; reopen it")
}

#[cfg(unix)]
mod platform {
    use super::*;
    use crate::file::{durability_unknown, unix_identity};
    use crate::SecretError;
    use rustix::fs::{self, AtFlags, Mode, OFlags};
    use std::io::{Read, Write};
    use std::os::fd::AsFd;
    use std::os::unix::fs::MetadataExt;
    use std::time::UNIX_EPOCH;

    const DIR: OFlags = OFlags::RDONLY
        .union(OFlags::DIRECTORY)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::CLOEXEC);
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const SEARCH: OFlags = OFlags::PATH;
    #[cfg(any(target_vendor = "apple", target_os = "freebsd", target_os = "netbsd"))]
    const SEARCH: OFlags = OFlags::from_bits_retain(libc::O_SEARCH as _);
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "netbsd",
    )))]
    const SEARCH: OFlags = OFlags::empty();
    const ENTRY: OFlags = OFlags::NOFOLLOW
        .union(OFlags::CLOEXEC)
        .union(OFlags::NONBLOCK);
    const PRIVATE: Mode = Mode::RUSR.union(Mode::WUSR).union(Mode::XUSR);
    const EXPOSURE_FILE: &str = ".exposed~";

    pub(in crate::file) struct Directory(File);

    enum CredentialDirectory {
        Private(Directory),
        Exposed(Exposure, Option<File>),
    }

    struct Exposure {
        identity: FileIdentity,
        created: Option<std::time::Duration>,
    }

    impl Exposure {
        fn from_metadata(metadata: &std::fs::Metadata) -> Self {
            Self {
                identity: unix_identity(metadata),
                created: metadata
                    .created()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok()),
            }
        }

        fn name(&self) -> String {
            format!(
                ".oauth-exposed~{:x}.{:x}",
                self.identity.device, self.identity.index
            )
        }

        fn creation_stamp(&self) -> Option<String> {
            self.created
                .map(|birth| format!("{:032x}", birth.as_nanos()))
        }
    }

    impl Directory {
        pub(in crate::file) fn open(path: &Path) -> io::Result<Self> {
            Ok(Self(fs::open(path, DIR, Mode::empty())?.into()))
        }

        pub(in crate::file) fn open_search(path: &Path) -> io::Result<Self> {
            Ok(Self(fs::open(path, DIR | SEARCH, Mode::empty())?.into()))
        }

        pub(in crate::file) fn open_ancestor(path: &Path) -> io::Result<Self> {
            Ok(Self(
                fs::open(path, DIR - OFlags::NOFOLLOW, Mode::empty())?.into(),
            ))
        }

        pub(in crate::file) fn open_private(
            parent: Option<&Self>,
            name: &OsStr,
            deleting: Option<&str>,
        ) -> Result<(Self, bool), SecretError> {
            let fd = parent.map_or(fs::CWD, |dir| dir.file().as_fd());
            let file = match fs::openat(fd, name, DIR, Mode::empty()) {
                Ok(fd) => File::from(fd),
                Err(rustix::io::Errno::ACCESS) => {
                    let anchor = match open_permission_anchor(fd, name) {
                        Ok(anchor) => anchor,
                        #[cfg(any(
                            target_vendor = "apple",
                            target_os = "freebsd",
                            target_os = "netbsd",
                            target_os = "openbsd",
                            target_os = "dragonfly",
                        ))]
                        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                            return restore_relative_permissions(
                                parent.ok_or_else(moved)?.file(),
                                name,
                                None,
                                deleting,
                            )
                            .map(|(file, missing)| (Self(file), missing));
                        }
                        Err(error) => return Err(error.into()),
                    };
                    let metadata = anchor.metadata()?;
                    check_owner(metadata.uid())?;
                    if let Some(key) = deleting {
                        if can_search_privately(metadata.mode()) && !entry_exists(&anchor, key)? {
                            let entry = fs::statat(fd, name, AtFlags::SYMLINK_NOFOLLOW)
                                .map_err(io::Error::from)?;
                            if stat_identity(&entry) != unix_identity(&metadata) {
                                return Err(moved().into());
                            }
                            let file = with_permissions(
                                Mode::from_raw_mode(metadata.mode() as fs::RawMode),
                                Mode::RUSR,
                                |mode| restore_permissions(&anchor, mode),
                                || Ok(fs::openat(&anchor, ".", DIR, Mode::empty())?.into()),
                            )
                            .map_err(durability_unknown)?;
                            return Ok((Self(file), true));
                        }
                    }
                    make_private(&anchor, None, |mode| restore_permissions(&anchor, mode))?;
                    File::from(
                        fs::openat(&anchor, ".", DIR, Mode::empty()).map_err(io::Error::from)?,
                    )
                }
                Err(error) => return Err(io::Error::from(error).into()),
            };
            let metadata = file.metadata()?;
            check_owner(metadata.uid())?;
            if let Some(key) = deleting {
                if can_search_privately(metadata.mode()) && !entry_exists(&file, key)? {
                    return Ok((Self(file), true));
                }
            }
            if metadata.mode() & 0o7777 != 0o700
                && (deleting.is_none() || metadata.mode() & 0o722 != 0o700)
            {
                fs::fchmod(&file, PRIVATE).map_err(io::Error::from)?;
            }
            Ok((Self(file), false))
        }

        pub(in crate::file) fn create_child(&self, name: &OsStr) -> io::Result<()> {
            if self.mkdir_child(name)? {
                Self::open_private(Some(self), name, None).map_err(io::Error::other)?;
            }
            Ok(())
        }

        fn mkdir_child(&self, name: &OsStr) -> io::Result<bool> {
            match fs::mkdirat(&self.0, name, PRIVATE) {
                Ok(()) => Ok(true),
                Err(rustix::io::Errno::EXIST)
                    if fs::FileType::from_raw_mode(
                        fs::statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)?.st_mode,
                    ) == fs::FileType::Directory =>
                {
                    Ok(false)
                }
                Err(error) => Err(error.into()),
            }
        }

        #[cfg(any(target_os = "openbsd", target_os = "dragonfly"))]
        pub(in crate::file) fn read_search_only(
            path: &Path,
            key: &str,
        ) -> io::Result<Option<String>> {
            let parent = Self::open_ancestor(path.parent().ok_or_else(moved)?)?;
            let name = path.file_name().ok_or_else(moved)?;
            let stat = fs::statat(&parent.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
            let identity = protected_child(&parent.0, &stat)?;
            let relative = Path::new(name).join(key);
            let entry = fs::openat(&parent.0, relative, OFlags::RDONLY | ENTRY, Mode::empty());
            let after = fs::statat(&parent.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
            if protected_child(&parent.0, &after)? != identity {
                return Err(moved());
            }
            read_entry(entry, |_| Ok(()))
        }

        pub(in crate::file) fn check_credential_parent(&self, child: &OsStr) -> io::Result<()> {
            let metadata = self.0.metadata()?;
            check_owner(metadata.uid())?;
            #[cfg(any(target_vendor = "apple", target_os = "linux"))]
            if has_extended_acl(&self.0)? {
                match fs::openat(&self.0, child, DIR, Mode::empty()) {
                    Ok(file) => record_directory_exposure(&File::from(file))?,
                    Err(rustix::io::Errno::ACCESS) => {
                        record_directory_exposure(&open_permission_anchor(&self.0, child)?)?;
                    }
                    Err(rustix::io::Errno::NOENT) => {}
                    Err(error) => return Err(error.into()),
                }
                return Err(extended_acl());
            }
            #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
            let _ = child;
            if metadata.mode() & 0o022 != 0 {
                return Err(io::Error::other(
                    "remove group and other write permissions from the secret store",
                ));
            }
            Ok(())
        }

        pub(in crate::file) fn check_credential_directory(&self, parent: &Self) -> io::Result<()> {
            let metadata = self.0.metadata()?;
            check_owner(metadata.uid())?;
            let exposure = Exposure::from_metadata(&metadata);
            parent.record_acl_exposure(&self.0, &exposure)?;
            if exposed_mode(metadata.mode()) {
                record_directory_exposure(&self.0)?;
                parent.record_exposure(&exposure)?;
                return Err(exposed_credentials());
            }
            if entry_exists(&self.0, EXPOSURE_FILE)? || parent.has_exposure(&exposure)? {
                return Err(exposed_credentials());
            }
            if metadata.mode() & 0o7777 != 0o700 {
                return Err(io::Error::other(
                    "set credential directory permissions to 0700 and reopen the store",
                ));
            }
            Ok(())
        }

        fn has_exposure(&self, exposure: &Exposure) -> io::Result<bool> {
            let marker = match self.open_entry(&exposure.name(), OFlags::RDONLY) {
                Ok(marker) => marker,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
                Err(error) => return Err(error),
            };
            check_credential_leaf(&marker)?;
            let mut observed = Vec::new();
            marker.take(33).read_to_end(&mut observed)?;
            // Legacy and incomplete records still identify exposure when birth is unknown.
            if observed.len() != 32
                || !observed
                    .iter()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            {
                return Ok(true);
            }
            Ok(exposure
                .creation_stamp()
                .is_none_or(|stamp| observed == stamp.as_bytes()))
        }

        fn record_exposure(&self, exposure: &Exposure) -> io::Result<()> {
            let mut marker = self.open_marker(&exposure.name())?;
            marker.set_len(0)?;
            if let Some(stamp) = exposure.creation_stamp() {
                marker.write_all(stamp.as_bytes())?;
            }
            marker.sync_all()?;
            self.0.sync_all()
        }

        fn record_acl_exposure(&self, file: &File, exposure: &Exposure) -> io::Result<()> {
            #[cfg(any(target_vendor = "apple", target_os = "linux"))]
            if has_extended_acl(file)? {
                record_directory_exposure(file)?;
                self.record_exposure(exposure)?;
                return Err(extended_acl());
            }
            #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
            let _ = (file, exposure);
            Ok(())
        }

        pub(in crate::file) fn open_credentials(
            &self,
            name: &OsStr,
            expected: Option<FileIdentity>,
            lock_parent: impl FnOnce(&File) -> Result<(), SecretError>,
        ) -> Result<Self, SecretError> {
            self.open_credentials_with(name, expected, lock_parent, || {
                Ok(fs::openat(&self.0, name, DIR, Mode::empty())?.into())
            })
        }

        pub(in crate::file) fn open_credentials_with(
            &self,
            name: &OsStr,
            expected: Option<FileIdentity>,
            lock_parent: impl FnOnce(&File) -> Result<(), SecretError>,
            mut open: impl FnMut() -> io::Result<File>,
        ) -> Result<Self, SecretError> {
            let mut admit = || self.inspect_credentials(name, expected, &mut open);
            // Observe and record exposure before a competing parent lock can delay us.
            let _observed = match admit() {
                Ok(directory) => Some(directory),
                Err(error) if error.kind() == io::ErrorKind::NotFound && expected.is_none() => None,
                Err(error) => return Err(error.into()),
            };
            let guard = self.pin()?;
            lock_parent(&guard)?;
            self.check_credential_parent(name)?;
            let replaced = match admit() {
                Ok(CredentialDirectory::Private(directory)) => return Ok(directory),
                Ok(CredentialDirectory::Exposed(exposure, _pin)) if expected.is_none() => {
                    // Removing an empty directory checks emptiness before trusting any entry.
                    match fs::unlinkat(&self.0, name, AtFlags::REMOVEDIR) {
                        Err(rustix::io::Errno::NOTEMPTY | rustix::io::Errno::EXIST) => {
                            return Err(exposed_credentials().into())
                        }
                        result => result.map_err(io::Error::from)?,
                    }
                    Some(exposure)
                }
                Ok(CredentialDirectory::Exposed(..)) => return Err(exposed_credentials().into()),
                Err(error) if error.kind() == io::ErrorKind::NotFound && expected.is_none() => None,
                Err(error) => return Err(error.into()),
            };
            if let Some(exposure) = replaced {
                self.remove(&exposure.name())?;
            }
            if !self.mkdir_child(name)? {
                return Err(moved().into());
            }
            let (directory, _) = Self::open_private(Some(self), name, None)?;
            // This call created the directory, so any matching record belongs to a freed inode.
            self.remove(&Exposure::from_metadata(&directory.0.metadata()?).name())?;
            directory.check_credential_directory(self)?;
            Ok(directory)
        }

        fn inspect_credentials(
            &self,
            name: &OsStr,
            expected: Option<FileIdentity>,
            open: impl FnOnce() -> io::Result<File>,
        ) -> io::Result<CredentialDirectory> {
            let file = match open() {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    let entry = fs::statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
                    check_owner(entry.st_uid)?;
                    if fs::FileType::from_raw_mode(entry.st_mode) != fs::FileType::Directory {
                        return Err(moved());
                    }
                    let identity = stat_identity(&entry);
                    let pin = open_permission_anchor(&self.0, name).ok();
                    let mut exposure = Exposure {
                        identity,
                        created: None,
                    };
                    let mut exposed = exposed_mode(entry.st_mode);
                    if let Some(file) = &pin {
                        let metadata = file.metadata()?;
                        check_owner(metadata.uid())?;
                        exposure = Exposure::from_metadata(&metadata);
                        if exposure.identity != identity {
                            return Err(moved());
                        }
                        self.record_acl_exposure(file, &exposure)?;
                        exposed |= exposed_mode(metadata.mode());
                    }
                    if exposed {
                        if let Some(file) = &pin {
                            record_directory_exposure(file)?;
                        } else {
                            #[cfg(any(
                                target_vendor = "apple",
                                target_os = "freebsd",
                                target_os = "netbsd",
                                target_os = "openbsd",
                                target_os = "dragonfly",
                            ))]
                            protect_exposure(
                                Mode::from_raw_mode(entry.st_mode.into()),
                                |mode| chmod_child(&self.0, name, identity, mode),
                                || open_verified_child(&self.0, name, identity),
                                File::sync_all,
                            )?;
                            #[cfg(not(any(
                                target_vendor = "apple",
                                target_os = "freebsd",
                                target_os = "netbsd",
                                target_os = "openbsd",
                                target_os = "dragonfly",
                            )))]
                            return Err(error);
                        }
                        self.record_exposure(&exposure)?;
                        return Ok(CredentialDirectory::Exposed(exposure, pin));
                    }
                    if self.has_exposure(&exposure)? {
                        return Ok(CredentialDirectory::Exposed(exposure, pin));
                    }
                    if expected.is_some_and(|expected| identity != expected) {
                        return Err(moved());
                    }
                    if let Some(anchor) = pin {
                        make_private(&anchor, Some(identity), |mode| {
                            restore_permissions(&anchor, mode)
                        })?;
                        File::from(fs::openat(&anchor, ".", DIR, Mode::empty())?)
                    } else {
                        #[cfg(any(
                            target_vendor = "apple",
                            target_os = "freebsd",
                            target_os = "netbsd",
                            target_os = "openbsd",
                            target_os = "dragonfly",
                        ))]
                        {
                            restore_relative_permissions(&self.0, name, Some(identity), None)
                                .map_err(io::Error::other)?
                                .0
                        }
                        #[cfg(not(any(
                            target_vendor = "apple",
                            target_os = "freebsd",
                            target_os = "netbsd",
                            target_os = "openbsd",
                            target_os = "dragonfly",
                        )))]
                        return Err(error);
                    }
                }
                Err(error) => return Err(error),
            };
            let metadata = file.metadata()?;
            check_owner(metadata.uid())?;
            let exposure = Exposure::from_metadata(&metadata);
            self.record_acl_exposure(&file, &exposure)?;
            if exposed_mode(metadata.mode()) {
                record_directory_exposure(&file)?;
                self.record_exposure(&exposure)?;
                return Ok(CredentialDirectory::Exposed(exposure, Some(file)));
            }
            if entry_exists(&file, EXPOSURE_FILE)? || self.has_exposure(&exposure)? {
                return Ok(CredentialDirectory::Exposed(exposure, Some(file)));
            }
            if expected.is_some_and(|expected| exposure.identity != expected) {
                return Err(moved());
            }
            if metadata.mode() & 0o7777 != 0o700 {
                fs::fchmod(&file, PRIVATE)?;
            }
            Ok(CredentialDirectory::Private(Self(file)))
        }

        pub(in crate::file) fn file(&self) -> &File {
            &self.0
        }

        pub(in crate::file) fn pin(&self) -> io::Result<File> {
            Ok(fs::openat(&self.0, ".", DIR, Mode::empty())?.into())
        }

        pub(in crate::file) fn check_attachment(
            &self,
            path: &Path,
            identity: FileIdentity,
            parent: FileIdentity,
        ) -> io::Result<()> {
            let actual_parent = fs::statat(&self.0, "..", AtFlags::empty())?;
            if actual_parent.st_dev as u64 != parent.device
                || actual_parent.st_ino as u64 != parent.index
                || path_identity(path)? != identity
            {
                return Err(moved());
            }
            Ok(())
        }

        pub(in crate::file) fn open_marker(&self, name: &str) -> io::Result<File> {
            let file = match self.create_entry(name, OFlags::RDWR) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    self.open_entry(name, OFlags::RDWR)?
                }
                Err(error) => return Err(error),
            };
            check_credential_leaf(&file)?;
            #[cfg(any(target_vendor = "apple", target_os = "linux"))]
            check_no_extended_acl(&file)?;
            Ok(file)
        }

        pub(in crate::file) fn open_bound_marker(
            &self,
            name: &str,
            binding: &[u8],
            stage: &str,
        ) -> io::Result<Option<File>> {
            let marker = match self.open_entry(name, OFlags::RDWR) {
                Ok(file) => {
                    self.check_credential_leaf(&file)?;
                    let mut observed = Vec::new();
                    (&file)
                        .take(binding.len() as u64 + 1)
                        .read_to_end(&mut observed)?;
                    if observed.strip_prefix(binding) == Some(b"/") {
                        return Ok(Some(file));
                    }
                    Some(file)
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            // Only the recorded parent can corroborate a populated directory's exposure history.
            for entry in fs::Dir::read_from(&self.0)? {
                let entry = entry?;
                let child = entry.file_name().to_bytes();
                if child != b"."
                    && child != b".."
                    && child != name.as_bytes()
                    && child != stage.as_bytes()
                {
                    return Err(io::Error::other(
                        "use the recorded parent for the populated credential directory",
                    ));
                }
            }
            Ok(marker)
        }

        #[cfg(all(target_os = "linux", feature = "linux-service"))]
        pub(in crate::file) fn contains(&self, name: &str) -> io::Result<bool> {
            entry_exists(&self.0, name)
        }

        pub(in crate::file) fn check_marker(
            &self,
            name: &str,
            held: &File,
            binding: &[u8],
        ) -> io::Result<()> {
            let file = self.open_entry(name, OFlags::RDONLY)?;
            if unix_identity(&file.metadata()?) != unix_identity(&held.metadata()?) {
                return Err(moved());
            }
            self.check_credential_leaf(&file)?;
            let mut observed = Vec::new();
            file.take(binding.len() as u64 + 1)
                .read_to_end(&mut observed)?;
            if observed != binding {
                return Err(moved());
            }
            self.check_credential_stage(name, held)
        }

        pub(in crate::file) fn open_stage(&self, name: &str) -> io::Result<File> {
            self.create_entry(name, OFlags::WRONLY)
        }

        pub(in crate::file) fn open_credential_stage(&self, name: &str) -> io::Result<File> {
            let file = self.open_stage(name)?;
            if let Err(error) = self.check_credential_leaf(&file) {
                self.remove(name)?;
                return Err(error);
            }
            Ok(file)
        }

        pub(in crate::file) fn check_credential_stage(
            &self,
            name: &str,
            file: &File,
        ) -> io::Result<()> {
            let entry = fs::statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
            if stat_identity(&entry) != unix_identity(&file.metadata()?) {
                return Err(io::Error::other(
                    "the staged credential changed; retry the write",
                ));
            }
            self.check_credential_leaf(file)
        }

        fn create_entry(&self, name: &str, flags: OFlags) -> io::Result<File> {
            let file = self.open_entry(name, flags | OFlags::CREATE | OFlags::EXCL)?;
            if let Err(error) = fs::fchmod(&file, Mode::RUSR | Mode::WUSR) {
                self.remove(name)?;
                return Err(error.into());
            }
            Ok(file)
        }

        fn open_entry(&self, name: &str, flags: OFlags) -> io::Result<File> {
            let mode = Mode::RUSR | Mode::WUSR;
            let file = File::from(fs::openat(&self.0, name, flags | ENTRY, mode)?);
            if !file.metadata()?.is_file() {
                return Err(io::Error::other("secret storage requires a regular file"));
            }
            Ok(file)
        }

        pub(in crate::file) fn read(&self, name: &str) -> io::Result<Option<String>> {
            self.read_entry(name, |_| Ok(()))
        }

        pub(in crate::file) fn read_credential(&self, name: &str) -> io::Result<Option<String>> {
            self.read_entry(name, |file| self.check_credential_leaf(file))
        }

        fn check_credential_leaf(&self, file: &File) -> io::Result<()> {
            #[cfg(any(target_vendor = "apple", target_os = "linux"))]
            if has_extended_acl(file)? {
                record_directory_exposure(&self.0)?;
                return Err(extended_acl());
            }
            check_credential_leaf(file)
        }

        fn read_entry(
            &self,
            name: &str,
            check: impl FnOnce(&File) -> io::Result<()>,
        ) -> io::Result<Option<String>> {
            let entry = fs::openat(&self.0, name, OFlags::RDONLY | ENTRY, Mode::empty());
            read_entry(entry, check)
        }

        pub(in crate::file) fn install(&self, stage: &str, name: &str) -> io::Result<()> {
            Ok(fs::renameat(&self.0, stage, &self.0, name)?)
        }

        fn install_exposure_marker(
            &self,
            sync: &mut impl FnMut(&File) -> io::Result<()>,
        ) -> io::Result<()> {
            let marker = match self.open_entry(EXPOSURE_FILE, OFlags::RDONLY) {
                Ok(marker) if check_credential_leaf(&marker).is_ok() => marker,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    self.create_entry(EXPOSURE_FILE, OFlags::WRONLY)?
                }
                _ => {
                    self.set_aside(EXPOSURE_FILE)?;
                    self.create_entry(EXPOSURE_FILE, OFlags::WRONLY)?
                }
            };
            sync(&marker)?;
            sync(&self.0)
        }

        fn set_aside(&self, name: &str) -> io::Result<()> {
            // Only the owner can add entries now, so one of these names is free.
            for suffix in 0..=fs::Dir::read_from(&self.0)?.count() {
                let aside = format!("{name}.{suffix}");
                if !entry_exists(&self.0, aside.as_str())? {
                    return Ok(fs::renameat(&self.0, name, &self.0, aside)?);
                }
            }
            Err(io::Error::other(
                "remove other users' access to the exposed credential directory",
            ))
        }

        pub(in crate::file) fn remove(&self, name: &str) -> io::Result<()> {
            match fs::unlinkat(&self.0, name, AtFlags::empty()) {
                Ok(()) | Err(rustix::io::Errno::NOENT) => Ok(()),
                Err(error) => Err(error.into()),
            }
        }

        /// Open or create a verified `0600` flight lock file inside this pinned directory
        /// with `O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK`, checking owner, link count, mode, and ACLs.
        pub(in crate::file) fn open_flight_marker(&self, name: &str) -> io::Result<File> {
            self.open_marker(name)
        }

        /// List regular filenames matching prefix and suffix in this pinned directory.
        pub(in crate::file) fn list_prefixed_entries(
            &self,
            prefix: &str,
            suffix: &str,
        ) -> io::Result<Vec<String>> {
            let mut names = Vec::new();
            let dir = self.pin()?;
            for entry in fs::Dir::read_from(&dir)? {
                let entry = entry?;
                if let Ok(name) = std::str::from_utf8(entry.file_name().to_bytes()) {
                    if name.starts_with(prefix) && name.ends_with(suffix) {
                        names.push(name.to_owned());
                    }
                }
            }
            Ok(names)
        }

        /// Remove `name` only if it still refers to the same inode as `held` (avoiding unlinking
        /// a replaced file if another holder raced), and ignore `ENOENT`.
        pub(in crate::file) fn remove_if_same(&self, name: &str, held: &File) -> io::Result<()> {
            let expected = unix_identity(&held.metadata()?);
            match fs::statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(entry) if stat_identity(&entry) == expected => self.remove(name),
                Ok(_) | Err(rustix::io::Errno::NOENT) => Ok(()),
                Err(error) => Err(error.into()),
            }
        }
    }

    fn make_private(
        file: &File,
        expected: Option<FileIdentity>,
        chmod: impl FnOnce(Mode) -> io::Result<()>,
    ) -> io::Result<()> {
        let metadata = file.metadata()?;
        if expected.is_some_and(|identity| unix_identity(&metadata) != identity) {
            return Err(moved());
        }
        check_owner(metadata.uid())?;
        if metadata.mode() & 0o7777 != 0o700 {
            chmod(PRIVATE)?;
        }
        Ok(())
    }

    fn with_permissions<T>(
        original: Mode,
        needed: Mode,
        chmod: impl Fn(Mode) -> io::Result<()>,
        action: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        if original.contains(needed) {
            return action();
        }
        chmod(original | needed)?;
        let result = action();
        chmod(original)?;
        result
    }

    fn check_owner(uid: libc::uid_t) -> io::Result<()> {
        // geteuid takes no arguments and returns the process's effective user ID.
        if uid != unsafe { libc::geteuid() } {
            return Err(io::Error::other(
                "the effective user must own the secret store",
            ));
        }
        Ok(())
    }

    fn read_entry(
        entry: rustix::io::Result<std::os::fd::OwnedFd>,
        check: impl FnOnce(&File) -> io::Result<()>,
    ) -> io::Result<Option<String>> {
        let mut file = match entry {
            Ok(file) => File::from(file),
            Err(rustix::io::Errno::NOENT) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("secret storage requires a regular file"));
        }
        check(&file)?;
        let mut value = String::new();
        file.read_to_string(&mut value)?;
        Ok(Some(value))
    }

    fn entry_exists(parent: &File, name: impl rustix::path::Arg) -> io::Result<bool> {
        match fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(_) => Ok(true),
            Err(rustix::io::Errno::NOENT) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    fn can_search_privately(mode: u32) -> bool {
        mode & 0o122 == 0o100
    }

    fn stat_identity(entry: &fs::Stat) -> FileIdentity {
        FileIdentity {
            device: entry.st_dev as u64,
            index: entry.st_ino as u64,
        }
    }

    fn check_credential_leaf(file: &File) -> io::Result<()> {
        let metadata = file.metadata()?;
        check_owner(metadata.uid())?;
        if metadata.nlink() != 1 {
            return Err(io::Error::other("a credential leaf requires a single link"));
        }
        if metadata.mode() & 0o7777 != 0o600 {
            return Err(io::Error::other("set credential leaf permissions to 0600"));
        }
        Ok(())
    }

    /// Recording exposure sets the sticky bit before its marker is durable, and keeps it on a
    /// populated directory, so a recording cut short still marks the directory exposed.
    fn exposed_mode(mode: impl Into<u32>) -> bool {
        mode.into() & 0o1077 != 0
    }

    fn exposed_credentials() -> io::Error {
        io::Error::other("remove the exposed credential directory and reopen the store")
    }

    fn record_directory_exposure(anchor: &File) -> io::Result<()> {
        let metadata = anchor.metadata()?;
        check_owner(metadata.uid())?;
        protect_exposure(
            Mode::from_raw_mode(metadata.mode() as fs::RawMode),
            |mode| restore_permissions(anchor, mode),
            || Ok(fs::openat(anchor, ".", DIR, Mode::empty())?.into()),
            File::sync_all,
        )
    }

    fn protect_exposure(
        original: Mode,
        chmod: impl Fn(Mode) -> io::Result<()>,
        open: impl FnOnce() -> io::Result<File>,
        mut sync: impl FnMut(&File) -> io::Result<()>,
    ) -> io::Result<()> {
        // Without group or other bits, others cannot add, unlink or rename entries here.
        let working = PRIVATE | Mode::SVTX;
        if working != original {
            chmod(working)?;
        }
        let mut populated = false;
        let result = (|| {
            let directory = Directory(open()?);
            for entry in fs::Dir::read_from(directory.file())? {
                if !matches!(entry?.file_name().to_bytes(), b"." | b"..") {
                    populated = true;
                    // The refusal travels with populated directories, even across parents.
                    return directory.install_exposure_marker(&mut sync);
                }
            }
            Ok(())
        })();
        // The sticky bit keeps others from unlinking the owner's marker once they can write again.
        let restored = if populated {
            original | Mode::SVTX
        } else {
            original
        };
        if restored != working {
            chmod(restored)?;
        }
        result
    }

    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    fn extended_acl() -> io::Error {
        io::Error::other("remove the extended ACL from the secret storage entry")
    }

    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    fn check_no_extended_acl(file: &File) -> io::Result<()> {
        if has_extended_acl(file)? {
            return Err(extended_acl());
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn has_extended_acl(file: &File) -> io::Result<bool> {
        use rustix::io::Errno;
        use std::os::fd::AsRawFd;

        let name = "system.posix_acl_access";
        let result = match fs::fgetxattr_query(file, name) {
            Err(Errno::BADF) => {
                // Linux cannot query xattrs directly through an O_PATH permission anchor.
                fs::getxattr_query(format!("/proc/self/fd/{}", file.as_raw_fd()), name)
            }
            result => result,
        };
        match result {
            Ok(_) => Ok(true),
            Err(Errno::NODATA | Errno::OPNOTSUPP) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    #[cfg(target_vendor = "apple")]
    fn has_extended_acl(file: &File) -> io::Result<bool> {
        use std::{ffi::c_void, os::fd::AsRawFd};
        unsafe extern "C" {
            fn acl_get_fd(fd: libc::c_int) -> *mut c_void;
            fn acl_free(acl: *mut c_void) -> libc::c_int;
        }
        // Darwin reads the extended ACL from the live descriptor.
        let acl = unsafe { acl_get_fd(file.as_raw_fd()) };
        if acl.is_null() {
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(libc::ENOENT) => Ok(false),
                _ => Err(error),
            };
        }
        // A non-null ACL belongs to this call and must be released.
        unsafe { acl_free(acl) };
        Ok(true)
    }

    fn open_permission_anchor(parent: impl AsFd, name: &OsStr) -> io::Result<File> {
        if SEARCH.is_empty() {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(fs::openat(parent, name, DIR | SEARCH, Mode::empty())?.into())
    }

    #[cfg(any(
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly",
    ))]
    fn restore_relative_permissions(
        parent: &File,
        name: &OsStr,
        expected: Option<FileIdentity>,
        deleting: Option<&str>,
    ) -> Result<(File, bool), SecretError> {
        let before =
            fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW).map_err(io::Error::from)?;
        let identity = protected_child(parent, &before)?;
        if expected.is_some_and(|expected| identity != expected) {
            return Err(moved().into());
        }
        if let Some(key) = deleting {
            if can_search_privately(before.st_mode.into())
                && !entry_exists(parent, Path::new(name).join(key))?
            {
                let after =
                    fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW).map_err(io::Error::from)?;
                if protected_child(parent, &after)? != identity {
                    return Err(moved().into());
                }
                let file = with_permissions(
                    Mode::from_raw_mode(before.st_mode.into()),
                    Mode::RUSR,
                    |mode| chmod_child(parent, name, identity, mode),
                    || open_verified_child(parent, name, identity),
                )
                .map_err(durability_unknown)?;
                return Ok((file, true));
            }
        }
        chmod_child(parent, name, identity, PRIVATE)?;
        Ok((open_verified_child(parent, name, identity)?, false))
    }

    #[cfg(any(
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly",
    ))]
    fn chmod_child(
        parent: &File,
        name: &OsStr,
        identity: FileIdentity,
        mode: Mode,
    ) -> io::Result<()> {
        let entry = fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
        if protected_child(parent, &entry)? != identity {
            return Err(moved());
        }
        Ok(fs::chmodat(parent, name, mode, AtFlags::SYMLINK_NOFOLLOW)?)
    }

    #[cfg(any(
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly",
    ))]
    fn open_verified_child(
        parent: &File,
        name: &OsStr,
        identity: FileIdentity,
    ) -> io::Result<File> {
        let file = File::from(fs::openat(parent, name, DIR, Mode::empty())?);
        if unix_identity(&file.metadata()?) != identity {
            return Err(moved());
        }
        Ok(file)
    }

    #[cfg(any(
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly",
    ))]
    fn protected_child(parent: &File, before: &fs::Stat) -> io::Result<FileIdentity> {
        check_owner(before.st_uid)?;
        if fs::FileType::from_raw_mode(before.st_mode) != fs::FileType::Directory {
            return Err(moved());
        }
        // The parent must prevent foreign renames of the owned child while the child is addressed by name.
        let metadata = parent.metadata()?;
        if (metadata.uid() != 0 && metadata.uid() != before.st_uid)
            || (metadata.mode() & 0o022 != 0 && metadata.mode() & 0o1000 == 0)
        {
            return Err(io::Error::other(
                "use a secret store parent protected from renames",
            ));
        }
        #[cfg(target_vendor = "apple")]
        check_no_extended_acl(parent)?;
        Ok(stat_identity(before))
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn restore_permissions(anchor: &File, mode: Mode) -> io::Result<()> {
        use std::os::fd::AsRawFd;
        match fs::chmodat(anchor, ".", mode, AtFlags::empty()) {
            Ok(()) => {}
            Err(rustix::io::Errno::ACCESS) => {
                // The live descriptor still names the directory when it grants no search access.
                fs::chmod(format!("/proc/self/fd/{}", anchor.as_raw_fd()), mode)?;
            }
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }

    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    fn restore_permissions(anchor: &File, mode: Mode) -> io::Result<()> {
        Ok(fs::fchmod(anchor, mode)?)
    }

    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "netbsd",
    ))]
    #[cfg(test)]
    #[path = "tests.rs"]
    mod tests;
}

#[cfg(not(unix))]
mod platform {
    use super::*;
    #[cfg(not(windows))]
    use crate::file::open_directory;
    #[cfg(windows)]
    use crate::file::open_directory_identity;
    use crate::file::{check_entry, parent_directory, read_file, remove_file};
    use std::{fs, path::PathBuf};

    pub(in crate::file) struct Directory {
        path: PathBuf,
        file: File,
    }

    impl Directory {
        pub(in crate::file) fn open(path: &Path) -> io::Result<Self> {
            #[cfg(windows)]
            let file = {
                use std::os::windows::fs::OpenOptionsExt;
                use windows_sys::Win32::Storage::FileSystem::{
                    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
                };
                fs::OpenOptions::new()
                    .write(true)
                    .share_mode(SHARE_READ_WRITE)
                    .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(path)?
            };
            #[cfg(not(windows))]
            let file = open_directory(path)?;
            let metadata = file.metadata()?;
            if !metadata.is_dir() || metadata.is_symlink() {
                return Err(moved());
            }
            let directory = Self {
                path: fs::canonicalize(path)?,
                file,
            };
            directory.entry("")?;
            Ok(directory)
        }

        #[cfg(windows)]
        pub(in crate::file) fn open_ancestor(path: &Path) -> io::Result<Self> {
            let path = fs::canonicalize(path)?;
            let file = open_directory_identity(&path)?;
            Ok(Self { path, file })
        }

        /// Reopens this directory for writing, which Windows requires to flush it.
        #[cfg(windows)]
        pub(in crate::file) fn flushable(&self) -> io::Result<Self> {
            let writable = Self::open(&self.path)?;
            if file_identity(&writable.file)? != file_identity(&self.file)? {
                return Err(moved());
            }
            Ok(writable)
        }

        pub(in crate::file) fn create_child(&self, name: &OsStr) -> io::Result<()> {
            let path = self.entry(name)?;
            match fs::create_dir(&path) {
                Err(error)
                    if error.kind() == io::ErrorKind::AlreadyExists
                        && check_entry(&path, true)? =>
                {
                    Ok(())
                }
                result => result,
            }
        }

        pub(in crate::file) fn file(&self) -> &File {
            &self.file
        }

        pub(in crate::file) fn pin(&self) -> io::Result<File> {
            #[cfg(windows)]
            let file = open_directory_identity(&self.path)?;
            #[cfg(not(windows))]
            let file = open_directory(&self.path)?;
            if file_identity(&file)? != file_identity(&self.file)? {
                return Err(moved());
            }
            Ok(file)
        }

        pub(in crate::file) fn check_attachment(
            &self,
            path: &Path,
            identity: FileIdentity,
            parent: FileIdentity,
        ) -> io::Result<()> {
            // The parent was pinned through its links, as `open_ancestor` opens it; the store was not.
            let parent_path = fs::canonicalize(parent_directory(path).ok_or_else(moved)?)?;
            if path_identity(&parent_path)? != parent || path_identity(path)? != identity {
                return Err(moved());
            }
            Ok(())
        }

        fn entry(&self, name: impl AsRef<Path>) -> io::Result<PathBuf> {
            if path_identity(&self.path)? != file_identity(&self.file)? {
                return Err(moved());
            }
            Ok(self.path.join(name))
        }

        pub(in crate::file) fn open_marker(&self, name: &str) -> io::Result<File> {
            let path = self.entry(name)?;
            check_entry(&path, false)?;
            let mut options = fs::OpenOptions::new();
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
                options
                    .share_mode(SHARE_READ_WRITE)
                    .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
            }
            let file = options.read(true).write(true).create(true).open(path)?;
            if !file.metadata()?.is_file() {
                return Err(io::Error::other("secret storage requires a regular file"));
            }
            Ok(file)
        }

        pub(in crate::file) fn open_stage(&self, name: &str) -> io::Result<File> {
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(self.entry(name)?)
        }

        pub(in crate::file) fn open_credential_stage(&self, name: &str) -> io::Result<File> {
            self.open_stage(name)
        }

        pub(in crate::file) fn read_credential(&self, name: &str) -> io::Result<Option<String>> {
            read_file(&self.entry(name)?)
        }

        pub(in crate::file) fn install(&self, stage: &str, name: &str) -> io::Result<()> {
            fs::rename(self.entry(stage)?, self.path.join(name))
        }

        pub(in crate::file) fn remove(&self, name: &str) -> io::Result<()> {
            remove_file(&self.entry(name)?)
        }

        pub(in crate::file) fn open_flight_marker(&self, name: &str) -> io::Result<File> {
            self.open_marker(name)
        }

        pub(in crate::file) fn list_prefixed_entries(
            &self,
            prefix: &str,
            suffix: &str,
        ) -> io::Result<Vec<String>> {
            let mut names = Vec::new();
            for entry in fs::read_dir(&self.path)? {
                let entry = entry?;
                if let Some(name) = entry.file_name().to_str() {
                    if name.starts_with(prefix) && name.ends_with(suffix) {
                        names.push(name.to_owned());
                    }
                }
            }
            Ok(names)
        }

        pub(in crate::file) fn remove_if_same(&self, name: &str, held: &File) -> io::Result<()> {
            let path = self.entry(name)?;
            match fs::OpenOptions::new().read(true).open(&path) {
                Ok(current) if file_identity(&current)? == file_identity(held)? => {
                    remove_file(&path)
                }
                Ok(_) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            }
        }
    }

    #[cfg(windows)]
    const SHARE_READ_WRITE: u32 = {
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        FILE_SHARE_READ | FILE_SHARE_WRITE
    };

    #[cfg(all(windows, test))]
    #[test]
    fn marker_share_mode_excludes_delete_access() {
        assert_eq!(SHARE_READ_WRITE, 0x0000_0003);
    }
}

pub(super) use platform::Directory;
