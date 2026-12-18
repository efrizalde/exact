use super::keyring::KeyringLocks;
use super::*;
use crate::file::tests::private_tempdir;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};

fn refuse_flush(_: &File) -> io::Result<()> {
    Err(io::Error::other("unexpected directory flush"))
}

fn warm(store: &KeyringLocks) {
    store.hold(Instant::now()).unwrap();
    store.hold_with(Instant::now(), refuse_flush).unwrap();
}

#[test]
fn seeded_unchanged_keyring_locks_do_not_flush_the_filesystem() {
    let temp = private_tempdir();
    let store = KeyringLocks::new(temp.path()).unwrap();
    let held = store.hold(Instant::now()).unwrap();
    assert!(matches!(store.hold(Instant::now()), Err(SecretError::Busy)));
    drop(held);
    let mut count = 0;
    let _guard = store
        .hold_with(Instant::now(), |file| {
            count += 1;
            file.sync_all()
        })
        .unwrap();
    assert_eq!(count, 0);

    // The provider choice and the credential fallback keep their own barriers.
    for root in ["provider", "files"] {
        let files = OAuthFileStore::coordination(temp.path().join(root)).unwrap();
        files.lease().unwrap();
        assert!(files
            .lease_with(lock_file, Directory::open, refuse_flush)
            .is_err());
    }
}

#[test]
fn seeded_a_visible_marker_does_not_establish_durable_setup() {
    let temp = private_tempdir();
    let path = temp.path().join("locks").join(OAUTH_DIR);
    let store = KeyringLocks::new(temp.path()).unwrap();
    let fail_last = |file: &File| {
        if path.join(LEASE_FILE).exists()
            && file_identity(file)? == crate::file::path_identity(&path)?
        {
            return refuse_flush(file);
        }
        file.sync_all()
    };
    assert!(store.hold_with(Instant::now(), fail_last).is_err());
    assert!(path.join(LEASE_FILE).exists());
    assert!(store.hold_with(Instant::now(), refuse_flush).is_err());
    let fresh = KeyringLocks::new(temp.path()).unwrap();
    assert!(fresh.hold_with(Instant::now(), refuse_flush).is_err());
    warm(&fresh);

    // Recovery that removed a stage but failed to flush must retry even
    // when no stage remains visible.
    for name in [LEASE_STAGE, STAGING_FILE] {
        fs::write(path.join(name), []).unwrap();
        assert!(fresh.hold_with(Instant::now(), fail_last).is_err());
        assert!(!path.join(name).exists());
        assert!(fresh.hold_with(Instant::now(), refuse_flush).is_err());
        warm(&fresh);
    }
}

#[test]
fn seeded_a_new_binding_must_be_confirmed_before_reuse() {
    let temp = private_tempdir();
    let path = temp.path().join("locks").join(OAUTH_DIR);
    let store = KeyringLocks::new(temp.path()).unwrap();
    warm(&store);
    let marker = path.join(LEASE_FILE);
    let other = path.join("replacement");
    fs::copy(&marker, &other).unwrap();
    fs::rename(other, marker).unwrap();
    assert!(store.hold_with(Instant::now(), refuse_flush).is_err());
    warm(&store);

    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(store.hold(Instant::now()).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(store.hold(Instant::now()).is_err());
}

#[test]
fn seeded_a_retargeted_parent_cannot_redirect_a_pinned_lease() {
    let first = private_tempdir();
    let second = private_tempdir();
    let link = first.path().join("current");
    symlink(first.path(), &link).unwrap();
    let store = KeyringLocks::new(&link).unwrap();
    warm(&store);
    warm(&KeyringLocks::new(second.path()).unwrap());
    fs::remove_file(&link).unwrap();
    symlink(second.path(), &link).unwrap();
    assert!(store.hold(Instant::now()).is_err());
}
