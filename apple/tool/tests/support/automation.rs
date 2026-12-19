use exact_apple_tool::simulator::Simulator;
use std::panic::{catch_unwind, resume_unwind, UnwindSafe};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

pub(super) fn with_simulator<T>(name: &str, check: impl FnOnce(&Simulator) -> T + UnwindSafe) -> T {
    assert!(
        std::env::var_os("EXACT_TEST_BOOTED_SIMULATOR").is_none(),
        "unset EXACT_TEST_BOOTED_SIMULATOR so the probe owns its simulator"
    );
    let session = format!("{name}-{}", std::process::id());
    let mut device = Simulator::named_for_automation(&session).unwrap();
    let result = catch_unwind(|| check(&device));
    let cleanup = device.delete();
    // Preserve the original assertion. Drop can retry a failed deletion.
    let value = result.unwrap_or_else(|panic| {
        if let Err(error) = &cleanup {
            eprintln!("cleanup failed for {}: {error}", device.id);
        }
        resume_unwind(panic)
    });
    cleanup.unwrap();
    value
}

pub(super) fn check_cleanup(probe: impl FnOnce()) {
    const CASE: &str = "EXACT_PROBE_CLEANUP_CASE";
    if std::env::var_os(CASE).is_some() {
        assert!(std::env::var_os("EXACT_APPLE_TOOLS").is_some());
        return probe();
    }
    // The child runs the real assertion path with isolated compiler and device commands.
    for failure in ["boot", "assertion"] {
        let dir = tempfile::tempdir().unwrap();
        let xcrun = dir.path().join("xcrun");
        fs::write(
            &xcrun,
            r#"#!/bin/sh
set -eu
case "$1" in
  --sdk) echo "$EXACT_APPLE_TOOLS"; exit 0 ;;
  swiftc) exit 0 ;;
  simctl) ;;
  *) exit 2 ;;
esac
case "$2" in
  list) cat "$INVENTORY" ;;
  create) echo owned-probe ;;
  boot) if [ "$EXACT_PROBE_CLEANUP_CASE" = boot ]; then echo failed-boot >&2; exit 1; fi ;;
  spawn) if [ "$4" = launchctl ]; then echo 'state = running'; else echo failed-assertion; fi ;;
  shutdown) ;;
  delete)
    echo "$3" >> "$EXACT_APPLE_TOOLS/deleted"
    if [ ! -f "$EXACT_APPLE_TOOLS/retry" ]; then
      touch "$EXACT_APPLE_TOOLS/retry"
      echo first-delete-failed >&2
      exit 1
    fi ;;
  *) exit 2 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&xcrun, fs::Permissions::from_mode(0o755)).unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "failed_startup_and_assertions_keep_the_cleanup_error_and_retry_deletion",
                "--nocapture",
            ])
            .env_remove("EXACT_TEST_BOOTED_SIMULATOR")
            .env("EXACT_APPLE_TOOLS", dir.path())
            .env(
                "INVENTORY",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/simctl-inventory.json"),
            )
            .env(CASE, failure)
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{output:?}");
        assert!(errors.contains(&format!("failed-{failure}")), "{errors}");
        assert!(
            errors.contains("simctl delete owned-probe refused"),
            "{errors}"
        );
        assert!(errors.contains("first-delete-failed"), "{errors}");
        let deleted = fs::read_to_string(dir.path().join("deleted")).unwrap();
        assert_eq!(deleted, "owned-probe\nowned-probe\n", "{errors}");
    }
}
