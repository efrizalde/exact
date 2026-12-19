//! Run under an empty session bus and a disposable desktop keyring.
#![cfg(all(target_os = "linux", feature = "linux-service"))]

use exact_secrets::{
    CredentialLease, LeasedBackend, LinuxStore, LoggedFileBackend, OAuthFileStore, SecretError,
    TypedBackend,
};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

const APP: &str = "com.exact.notebookauth";

// Earlier releases take a full file lease on the keyring coordination directory.
fn previous_locks(root: &Path) -> OAuthFileStore {
    LoggedFileBackend::new(root.join(APP).join("locks"), Arc::default())
        .oauth_store()
        .unwrap()
}

#[test]
fn seeded_linux_service() {
    if let Ok(mode) = std::env::var("EXACT_TEST_PRIVATE_BUS") {
        let root = std::env::var_os("HOME").unwrap();
        let root = Path::new(&root);
        match mode.as_str() {
            "desktop" => exercise(root),
            "competing" => {
                let store = LinuxStore::open(root, APP, Arc::default()).unwrap();
                assert!(matches!(store.try_lease(), Err(SecretError::Busy)));
                assert!(matches!(
                    previous_locks(root).try_lease(),
                    Err(SecretError::Busy)
                ));
                assert!(matches!(store.try_flight("login"), Err(SecretError::Busy)));
            }
            "activatable" => {
                let journal = Arc::new(Mutex::new(Vec::new()));
                let store =
                    LinuxStore::open(root, "com.exact.activatable", journal.clone()).unwrap();
                assert!(store.read_typed("item").is_err());
                assert!(journal.lock().unwrap().is_empty());
            }
            "disconnected" => {
                let journal = Arc::new(Mutex::new(Vec::new()));
                assert!(LinuxStore::open(root, "com.exact.disconnected", journal.clone()).is_err());
                assert!(journal.lock().unwrap().is_empty());
            }
            _ => panic!("unknown private test"),
        }
        return;
    }
    session("desktop");
    session("activatable");
}

fn session(mode: &str) {
    let home = tempfile::tempdir().unwrap();
    if mode == "activatable" {
        std::fs::write(
            home.path().join("org.freedesktop.secrets.service"),
            "[D-BUS Service]\nName=org.freedesktop.secrets\nExec=/bin/false\n",
        )
        .unwrap();
    }
    let bus = home.path().join("bus.conf");
    std::fs::write(
        &bus,
        r#"<busconfig>
      <type>session</type><listen>unix:tmpdir=/tmp</listen>
      <auth>EXTERNAL</auth><servicedir>.</servicedir>
      <policy context="default">
        <allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/>
      </policy>
    </busconfig>"#,
    )
    .unwrap();
    let status = Command::new("dbus-run-session")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home.path())
        .env("XDG_RUNTIME_DIR", home.path())
        .env("EXACT_TEST_PRIVATE_BUS", mode)
        .arg("--config-file")
        .arg(bus)
        .arg("--")
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "seeded_linux_service", "--nocapture"])
        .status()
        .unwrap();
    assert!(status.success());
}

fn exercise(root: &Path) {
    let child = |mode| {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "seeded_linux_service"])
            .env("EXACT_TEST_PRIVATE_BUS", mode);
        cmd
    };
    assert!(child("disconnected")
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}/absent", root.display())
        )
        .status()
        .unwrap()
        .success());
    let remote = || LinuxStore::open_service(root, "com.exact.remote");
    assert!(remote().is_err());
    assert!(!root.join("com.exact.remote/files").exists());
    let files = Arc::new(Mutex::new(Vec::new()));
    let offline = || LinuxStore::open(root, "com.exact.offline", files.clone()).unwrap();
    offline().write_typed("item", Some("on disk")).unwrap();
    assert_eq!(files.lock().unwrap().len(), 1);

    assert!(LinuxStore::open_service(root, "com.exact.offline").is_err());

    let mut keyring = Command::new("gnome-keyring-daemon")
        .args(["--foreground", "--components=secrets", "--unlock", "-C"])
        .arg(root.join("keyring"))
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    keyring
        .stdin
        .take()
        .unwrap()
        .write_all(b"disposable")
        .unwrap();
    assert!(Command::new("gdbus")
        .args([
            "wait",
            "--session",
            "--timeout",
            "5",
            "org.freedesktop.secrets"
        ])
        .status()
        .unwrap()
        .success());
    assert_eq!(
        offline().read_typed("item").unwrap().as_deref(),
        Some("on disk")
    );
    assert_eq!(files.lock().unwrap().len(), 2);

    let journal = Arc::new(Mutex::new(Vec::new()));
    // A refusal must not pin a fresh account to files after the service starts.
    let service = remote().unwrap();
    service.write_typed("item", Some("online")).unwrap();
    assert_eq!(
        remote().unwrap().read_typed("item").unwrap().as_deref(),
        Some("online")
    );
    assert!(!root.join("com.exact.remote/files").exists());
    assert!(LinuxStore::open_service(root, "com.exact.offline").is_err());
    let open = |id| LinuxStore::open(root, id, journal.clone()).unwrap();
    let store = open(APP);
    assert!(journal.lock().unwrap().is_empty());
    store.write_typed("item", Some("ordinary")).unwrap();
    {
        let lease = store.lease().unwrap();
        lease.write_credential("item", Some("account")).unwrap();
        assert!(!lease
            .write_credential_if("item", None, &mut || false)
            .unwrap());
        assert_eq!(
            lease.read_credential("item").unwrap().as_deref(),
            Some("account")
        );
        let _flight = store.try_flight("login").unwrap();
        assert!(child("competing").status().unwrap().success());
    }
    {
        let earlier = previous_locks(root);
        let _lease = earlier.lease().unwrap();
        let _flight = earlier.try_flight("login").unwrap();
        assert!(matches!(store.try_lease(), Err(SecretError::Busy)));
        assert!(child("competing").status().unwrap().success());
    }
    assert_eq!(
        open(APP).read_typed("item").unwrap().as_deref(),
        Some("ordinary")
    );
    {
        let lease = store.try_lease().unwrap();
        let _flight = store.try_flight("login").unwrap();
        lease.write_credential("item", Some("changed")).unwrap();
        assert_eq!(
            lease.read_credential("item").unwrap().as_deref(),
            Some("changed")
        );
        lease.write_credential("item", None).unwrap();
        assert_eq!(lease.read_credential("item").unwrap(), None);
    }
    assert!(open("com.exact.other")
        .read_typed("item")
        .unwrap()
        .is_none());
    assert!(Command::new("gdbus")
        .args([
            "call",
            "--session",
            "-d",
            "org.freedesktop.secrets",
            "-o",
            "/org/freedesktop/secrets",
            "-m",
            "org.freedesktop.Secret.Service.Lock",
            "['/org/freedesktop/secrets/collection/login']"
        ])
        .status()
        .unwrap()
        .success());
    assert!(matches!(
        open(APP).read_typed("item"),
        Err(SecretError::UnavailableBeforeFirstUnlock(_))
    ));
    assert!(matches!(
        store.try_lease(),
        Err(SecretError::UnavailableBeforeFirstUnlock(_))
    ));
    keyring.kill().unwrap();
    keyring.wait().unwrap();
    assert!(store.try_lease().is_err());
    assert!(open(APP).read_typed("item").is_err());
    assert!(journal.lock().unwrap().is_empty());
}
