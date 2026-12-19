use super::*;

#[cfg(unix)]
#[test]
fn a_failed_probe_keeps_its_status_and_separate_streams() {
    let mut probe = Command::new("/bin/sh");
    probe.args(["-c", "printf ready; printf refused >&2; exit 7"]);
    let output = simctl_until(probe, "spawn probe", Duration::from_secs(5)).unwrap();
    assert_eq!(output.status.code(), Some(7));
    assert_eq!(output.stdout, b"ready");
    assert_eq!(output.stderr, b"refused");
}

#[cfg(unix)]
#[test]
fn a_stalled_probe_reports_its_last_progress_on_both_streams() {
    let mut probe = Command::new("/bin/sh");
    probe.args([
        "-c",
        "printf launched; printf 'waiting for tab' >&2; kill -STOP $$",
    ]);
    let error = simctl_until(probe, "launch --console", Duration::from_secs(1)).unwrap_err();
    assert!(
        matches!(error, Failure::Environment(ref message)
        if message == "simctl launch --console exceeded its 1s deadline. Check the command and CoreSimulator logs.\nstdout:\nlaunched\nstderr:\nwaiting for tab"),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn a_stopped_simctl_wait_is_killed_and_reaped_at_the_deadline() {
    let mut child = Command::new("/bin/sh")
        .args([
            "-c",
            "kill -STOP $$; exec /usr/bin/xcrun simctl list devices -j",
        ])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    let limit = Duration::from_millis(100);
    let before = Instant::now();
    let error = wait_for_simctl(&mut child, "bootstatus seeded-device -b", limit).unwrap_err();
    assert!(before.elapsed() < Duration::from_secs(5));
    assert!(
        error
            .to_string()
            .contains("bootstatus seeded-device -b exceeded its 100ms deadline. Check the command and CoreSimulator logs."),
        "{error}"
    );
    assert!(child.try_wait().unwrap().is_some());
    assert!(exact_session_host::lease::process_identity(pid)
        .unwrap()
        .is_none());
}

#[test]
fn springboard_deadline_keeps_the_last_poll_failure() {
    let mut budget = [1, 1].into_iter();
    let mut probes = Vec::new();
    let error = wait_for_springboard(
        "device",
        || Duration::from_secs(budget.next().unwrap_or(0)),
        |limit| {
            probes.push(limit);
            Err(Failure::environment("launchctl unavailable"))
        },
    )
    .unwrap_err();
    assert_eq!(probes, [Duration::from_secs(1)]);
    assert!(matches!(error, Failure::Environment(ref message)
        if message.contains("device") && message.contains("launchctl unavailable")));
}

#[test]
fn a_boot_that_uses_the_deadline_starts_no_springboard_probe() {
    let result = wait_for_springboard(
        "device",
        || Duration::ZERO,
        |_| panic!("cannot start launchctl after the boot deadline"),
    );
    assert!(matches!(result, Err(Failure::Environment(message)) if message.contains("device")));
}

#[test]
fn springboard_reports_the_last_launchctl_state_and_only_accepts_running() {
    let mut budget = Some(Duration::from_secs(1));
    let error = wait_for_springboard(
        "device",
        || budget.take().unwrap_or_default(),
        |_| Ok("other = running\n  state = waiting\n".into()),
    )
    .unwrap_err();
    assert!(error.to_string().contains("state = waiting"));
    let mut budget = Some(Duration::from_secs(60));
    wait_for_springboard(
        "device",
        || budget.take().unwrap_or_default(),
        |limit| {
            assert_eq!(limit, Duration::from_secs(30));
            Ok("  state = running\n".into())
        },
    )
    .unwrap();
}
