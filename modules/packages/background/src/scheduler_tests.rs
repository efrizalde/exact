use crate::desktop::{DesktopBackgroundHost, DesktopPlatform, DesktopWakeTimer, PowerState};
use crate::scheduler::{
    AppBackgroundScheduler, InvocationResult, SceneForegroundCursor, StoreRevisionTracker,
};
use crate::{
    availability_for_target, BackgroundError, BackgroundLifetime, BackgroundTaskDeclaration,
    BackgroundTaskKind, NetworkConstraint, OneShotSyncRequest, SyncRegistration, TaskConstraints,
    ANDROID_MIN_RECURRING_INTERVAL_MS, DESKTOP_MIN_RECURRING_INTERVAL_MS, MAX_SYNC_DURATION_MS,
};
use exact_module_schema::Target;

fn decl(
    id: &str,
    kind: BackgroundTaskKind,
    constraints: TaskConstraints,
) -> BackgroundTaskDeclaration {
    BackgroundTaskDeclaration {
        id: id.into(),
        kind,
        handler: format!("handle_{}", id.replace('.', "_")),
        constraints,
    }
}

#[derive(Default)]
struct RecordingTimer {
    armed: Vec<(u64, u64)>,
    disarms: usize,
    currently_armed: Option<(u64, u64)>,
}

impl DesktopWakeTimer for RecordingTimer {
    fn arm(&mut self, delay_ms: u64, tolerance_ms: u64) {
        self.armed.push((delay_ms, tolerance_ms));
        self.currently_armed = Some((delay_ms, tolerance_ms));
    }

    fn disarm(&mut self) {
        self.disarms += 1;
        self.currently_armed = None;
    }
}

#[test]
fn availability_reports_honest_host_specific_lifetimes_and_floors() {
    let ios = availability_for_target(Target::Ios);
    assert!(ios.supported);
    assert_eq!(ios.lifetime, BackgroundLifetime::SystemRelaunch);
    assert_eq!(ios.min_recurring_interval_ms, None);

    let android = availability_for_target(Target::Android);
    assert!(android.supported);
    assert_eq!(android.lifetime, BackgroundLifetime::SystemRelaunch);
    assert_eq!(
        android.min_recurring_interval_ms,
        Some(ANDROID_MIN_RECURRING_INTERVAL_MS)
    );

    for desktop in [Target::Macos, Target::Windows, Target::Linux] {
        let av = availability_for_target(desktop);
        assert!(av.supported);
        assert_eq!(av.lifetime, BackgroundLifetime::WhileRunning);
        assert_eq!(
            av.min_recurring_interval_ms,
            Some(DESKTOP_MIN_RECURRING_INTERVAL_MS)
        );
    }

    for unsupported in [Target::Web, Target::Tvos] {
        let av = availability_for_target(unsupported);
        assert!(!av.supported);
        assert_eq!(av.lifetime, BackgroundLifetime::None);
        assert_eq!(av.min_recurring_interval_ms, None);
        assert!(av.reason.is_some());
    }
}

#[test]
fn ios_physical_slot_round_robin_respects_due_times_restart_and_backward_clock_clamp() {
    let decls = vec![
        decl(
            "alpha",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        ),
        decl(
            "beta",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        ),
        decl(
            "gamma",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        ),
        decl(
            "daily",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        ),
    ];
    let mut sched = AppBackgroundScheduler::new(Target::Ios, "com.example.app", decls.clone());
    for id in ["gamma", "alpha", "beta"] {
        let mut_res = sched
            .register_sync(
                "acct-1",
                &SyncRegistration {
                    task_id: id.into(),
                    min_interval_ms: 60_000,
                    constraints: TaskConstraints::default(),
                },
                1_000,
            )
            .unwrap();
        assert_eq!(mut_res.slot_id, "com.example.app.refresh");
    }
    // 24h task shares the same physical `.refresh` slot but must NEVER run early!
    sched
        .register_sync(
            "acct-1",
            &SyncRegistration {
                task_id: "daily".into(),
                min_interval_ms: 86_400_000,
                constraints: TaskConstraints::default(),
            },
            1_000,
        )
        .unwrap();

    // Oversized duration is rejected.
    assert!(matches!(
        sched.register_sync(
            "acct-1",
            &SyncRegistration {
                task_id: "alpha".into(),
                min_interval_ms: (MAX_SYNC_DURATION_MS as u64) + 1,
                constraints: TaskConstraints::default(),
            },
            1_000,
        ),
        Err(BackgroundError::InvalidConstraint(_))
    ));

    // Undeclared task ID is refused.
    assert!(matches!(
        sched.register_sync(
            "acct-1",
            &SyncRegistration {
                task_id: "undeclared".into(),
                min_interval_ms: 60_000,
                constraints: TaskConstraints::default(),
            },
            1_000,
        ),
        Err(BackgroundError::UnknownTask(_))
    ));

    // Before due time (50_000 < 61_000): nothing is due.
    assert!(sched
        .begin_slot_wake("com.example.app.refresh", 50_000, |_, _| true)
        .is_none());

    // At 70_000: alpha, beta, gamma are due; daily (due at 86_401_000) is NOT due.
    let w1 = sched
        .begin_slot_wake("com.example.app.refresh", 70_000, |_, _| true)
        .unwrap();
    assert_eq!(w1.task_id, "alpha");
    sched.finish_invocation(&w1, InvocationResult::Done, 70_500, 30_000);

    // Persist snapshot and simulate cold restart at 71_000.
    let encoded = serde_json::to_string(&sched.snapshot()).unwrap();
    let decoded = serde_json::from_str(&encoded).unwrap();
    let mut restarted =
        AppBackgroundScheduler::from_snapshot(Target::Ios, "com.example.app", decls, decoded);

    let w2 = restarted
        .begin_slot_wake("com.example.app.refresh", 71_000, |_, _| true)
        .unwrap();
    assert_eq!(w2.task_id, "beta");
    restarted.finish_invocation(&w2, InvocationResult::Done, 71_500, 30_000);

    let w3 = restarted
        .begin_slot_wake("com.example.app.refresh", 72_000, |_, _| true)
        .unwrap();
    assert_eq!(w3.task_id, "gamma");
    restarted.finish_invocation(&w3, InvocationResult::Done, 72_500, 30_000);

    // Only daily remains undone, and it is NOT due at 120_000 -> must NOT run early!
    assert!(restarted
        .begin_slot_wake("com.example.app.refresh", 120_000, |_, _| true)
        .is_none());

    // Backward clock jump to 1_000 clamps due times to at most now + interval (61_000),
    // so alpha becomes due again at 61_000 rather than staying stuck at 130_500.
    assert!(restarted
        .begin_slot_wake("com.example.app.refresh", 1_000, |_, _| true)
        .is_none());
    let w4 = restarted
        .begin_slot_wake("com.example.app.refresh", 61_000, |_, _| true)
        .unwrap();
    assert_eq!(w4.task_id, "alpha");
}

#[test]
fn recurring_registration_is_idempotent_and_one_shot_preserves_in_flight_successor_demand() {
    let decls = vec![
        decl(
            "telemetry",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        ),
        decl(
            "outbox",
            BackgroundTaskKind::Processing,
            TaskConstraints::default(),
        ),
    ];
    let mut sched = AppBackgroundScheduler::new(Target::Android, "com.example.app", decls);

    let first = sched
        .register_sync(
            "acct-1",
            &SyncRegistration {
                task_id: "telemetry".into(),
                min_interval_ms: 60_000,
                constraints: TaskConstraints::default(),
            },
            10_000,
        )
        .unwrap();
    assert!(first.changed);
    assert_eq!(
        first.effective_interval_ms,
        Some(ANDROID_MIN_RECURRING_INTERVAL_MS)
    );
    assert_eq!(
        first.next_due_ms,
        Some(10_000 + ANDROID_MIN_RECURRING_INTERVAL_MS)
    );

    // Repeated launch 5 minutes later must NOT postpone eligibility.
    let repeat = sched
        .register_sync(
            "acct-1",
            &SyncRegistration {
                task_id: "telemetry".into(),
                min_interval_ms: 60_000,
                constraints: TaskConstraints::default(),
            },
            310_000,
        )
        .unwrap();
    assert!(!repeat.changed);
    assert_eq!(repeat.next_due_ms, first.next_due_ms);

    // One-shot demand arrives for outbox, starts executing, and a second demand arrives in-flight.
    sched
        .request_sync(
            "acct-1",
            &OneShotSyncRequest {
                task_id: "outbox".into(),
                min_delay_ms: 0,
            },
            50_000,
        )
        .unwrap();
    let active = sched
        .begin_slot_wake("outbox", 50_000, |_, _| true)
        .unwrap();
    assert!(sched.is_invocation_authorized(&active));

    sched
        .request_sync(
            "acct-1",
            &OneShotSyncRequest {
                task_id: "outbox".into(),
                min_delay_ms: 5_000,
            },
            51_000,
        )
        .unwrap();
    assert!(sched.is_invocation_authorized(&active));

    // Active wake finishes Done: successor demand MUST be preserved (due at 56,000).
    let next_due = sched.finish_invocation(&active, InvocationResult::Done, 52_000, 30_000);
    assert_eq!(next_due, Some(56_000));
    assert!(sched
        .begin_slot_wake("outbox", 55_999, |_, _| true)
        .is_none());
    let follow_up = sched
        .begin_slot_wake("outbox", 56_000, |_, _| true)
        .unwrap();
    assert_eq!(follow_up.task_id, "outbox");

    // Retry schedules backoff, expire_invocation revokes authority and still settles with backoff,
    // then Done removes one-shot cleanly.
    let retry_due = sched.finish_invocation(&follow_up, InvocationResult::Retry, 56_500, 30_000);
    assert_eq!(retry_due, Some(86_500));
    let retry_lease = sched
        .begin_slot_wake("outbox", 86_500, |_, _| true)
        .unwrap();
    assert!(sched.expire_invocation(&retry_lease));
    assert!(!sched.is_invocation_authorized(&retry_lease));
    // Even if caller passes Done after expire_invocation, settlement applies Expired backoff (R11).
    let exp_due = sched.finish_invocation(&retry_lease, InvocationResult::Done, 87_000, 30_000);
    assert_eq!(exp_due, Some(117_000));
    assert!(sched
        .begin_slot_wake("outbox", 87_001, |_, _| true)
        .is_none());
    let final_lease = sched
        .begin_slot_wake("outbox", 117_000, |_, _| true)
        .unwrap();
    assert_eq!(
        sched.finish_invocation(&final_lease, InvocationResult::Done, 117_500, 30_000),
        None
    );
    assert!(!sched.schedules().contains_key("outbox"));

    // Recurring task with a due one-shot that finishes Retry moves one_shot_due_ms to
    // now + retry_backoff_ms rather than leaving the past one-shot due time behind.
    sched
        .request_sync(
            "acct-1",
            &OneShotSyncRequest {
                task_id: "telemetry".into(),
                min_delay_ms: 0,
            },
            200_000,
        )
        .unwrap();
    let rec_one_shot = sched
        .begin_slot_wake("telemetry", 202_000, |_, _| true)
        .unwrap();
    let retry_due =
        sched.finish_invocation(&rec_one_shot, InvocationResult::Retry, 202_500, 30_000);
    assert_eq!(retry_due, Some(232_500));
    assert_eq!(
        sched.schedules()["telemetry"].one_shot_due_ms,
        Some(232_500)
    );
    assert!(sched
        .begin_slot_wake("telemetry", 202_501, |_, _| true)
        .is_none());
}

#[test]
fn stale_leases_cannot_mutate_state_and_same_account_interval_change_preserves_running_wake() {
    let decls = vec![decl(
        "vehicle",
        BackgroundTaskKind::Refresh,
        TaskConstraints::default(),
    )];
    let mut sched = AppBackgroundScheduler::new(Target::Ios, "com.example.app", decls);
    sched
        .register_sync(
            "acct-a",
            &SyncRegistration {
                task_id: "vehicle".into(),
                min_interval_ms: 60_000,
                constraints: TaskConstraints::default(),
            },
            1_000,
        )
        .unwrap();
    let lease1 = sched
        .begin_slot_wake("com.example.app.refresh", 70_000, |_, _| true)
        .unwrap();
    assert!(sched.is_invocation_authorized(&lease1));

    // Same account changes interval while wake is running -> running wake STAYS authorized!
    sched
        .register_sync(
            "acct-a",
            &SyncRegistration {
                task_id: "vehicle".into(),
                min_interval_ms: 120_000,
                constraints: TaskConstraints::default(),
            },
            71_000,
        )
        .unwrap();
    assert!(sched.is_invocation_authorized(&lease1));

    // Unregister and re-register revokes lease1; finishing revoked lease1 MUST NOT mutate new due time!
    sched.unregister_sync("vehicle");
    assert!(!sched.is_invocation_authorized(&lease1));
    sched
        .register_sync(
            "acct-a",
            &SyncRegistration {
                task_id: "vehicle".into(),
                min_interval_ms: 3_600_000,
                constraints: TaskConstraints::default(),
            },
            72_000,
        )
        .unwrap();
    let expected_due = 72_000 + 3_600_000;
    sched.finish_invocation(&lease1, InvocationResult::Retry, 72_500, 30_000);
    assert_eq!(
        sched.schedules()["vehicle"].next_recurring_due_ms,
        Some(expected_due)
    );
}

#[test]
fn durable_account_partition_epoch_fences_stale_wakes_and_prunes_retired_snapshot_schedules() {
    let decls = vec![decl(
        "vehicle",
        BackgroundTaskKind::Refresh,
        TaskConstraints::default(),
    )];
    let mut sched = AppBackgroundScheduler::new(Target::Ios, "com.example.app", decls.clone());
    sched
        .register_sync(
            "acct-a",
            &SyncRegistration {
                task_id: "vehicle".into(),
                min_interval_ms: 60_000,
                constraints: TaskConstraints::default(),
            },
            1_000,
        )
        .unwrap();
    let stale_lease = sched
        .begin_slot_wake("com.example.app.refresh", 70_000, |_, _| true)
        .unwrap();
    assert_eq!(stale_lease.account_partition_epoch, 0);
    assert!(sched.is_invocation_authorized(&stale_lease));

    // Simulate a crash between epoch bump and schedule deletion in a persisted snapshot.
    let mut crash_snap = sched.snapshot();
    crash_snap.account_epochs.insert("acct-a".into(), 1);
    let mut restarted = AppBackgroundScheduler::from_snapshot(
        Target::Ios,
        "com.example.app",
        decls.clone(),
        crash_snap,
    );
    // Retired-epoch schedule is pruned cleanly on restore!
    assert!(restarted.schedules().is_empty());
    assert_eq!(restarted.next_overall_deadline_ms(), None);

    // Re-signing in as acct-a gets epoch 1; stale epoch-0 lease stays refused.
    restarted
        .register_sync(
            "acct-a",
            &SyncRegistration {
                task_id: "vehicle".into(),
                min_interval_ms: 60_000,
                constraints: TaskConstraints::default(),
            },
            80_000,
        )
        .unwrap();
    assert!(!restarted.is_invocation_authorized(&stale_lease));
    let fresh_lease = restarted
        .begin_slot_wake("com.example.app.refresh", 150_000, |_, _| true)
        .unwrap();
    assert_eq!(fresh_lease.account_partition_epoch, 1);
    assert!(restarted.is_invocation_authorized(&fresh_lease));

    assert!(restarted.expire_invocation(&fresh_lease));
    assert!(!restarted.is_invocation_authorized(&fresh_lease));
}

#[test]
fn store_commit_invalidation_defers_suspended_scenes_and_never_misses_concurrent_commits() {
    let mut store = StoreRevisionTracker::default();
    let mut scene = SceneForegroundCursor::new(false);

    assert_eq!(store.record_commit(), 1);
    assert!(!scene.should_reconcile(store.revision()));

    let read_result = scene.enter_foreground(store.revision(), || {
        let snapshot_rev = store.revision();
        assert_eq!(store.record_commit(), 2);
        ("snapshot-v1", snapshot_rev)
    });
    assert_eq!(read_result, Some(("snapshot-v1", 1)));
    assert_eq!(scene.seen_revision(), 1);
    assert!(scene.should_reconcile(store.revision()));

    let second = scene.reconcile_if_stale(store.revision(), || ("snapshot-v2", store.revision()));
    assert_eq!(second, Some(("snapshot-v2", 2)));
    assert!(!scene.should_reconcile(store.revision()));
}

#[test]
fn desktop_windows_and_linux_hosts_disarm_on_gated_or_in_flight_and_use_relative_delays() {
    for platform in [DesktopPlatform::Windows, DesktopPlatform::Linux] {
        let decls = vec![
            decl(
                "refresh",
                BackgroundTaskKind::Refresh,
                TaskConstraints {
                    network: NetworkConstraint::Connected,
                    ..TaskConstraints::default()
                },
            ),
            decl(
                "heavy",
                BackgroundTaskKind::Processing,
                TaskConstraints {
                    network: NetworkConstraint::Unmetered,
                    ios: crate::IosTaskConstraints {
                        requires_external_power: true,
                    },
                    android: crate::AndroidTaskConstraints { charging: true },
                },
            ),
            decl(
                "outbox",
                BackgroundTaskKind::Processing,
                TaskConstraints {
                    network: NetworkConstraint::Connected,
                    ..TaskConstraints::default()
                },
            ),
        ];
        let mut host =
            DesktopBackgroundHost::new(platform, decls.clone(), RecordingTimer::default());
        assert_eq!(
            host.query_availability().lifetime,
            BackgroundLifetime::WhileRunning
        );
        assert_eq!(
            host.query_availability().min_recurring_interval_ms,
            Some(DESKTOP_MIN_RECURRING_INTERVAL_MS)
        );

        host.register_sync(
            "acct-1",
            &SyncRegistration {
                task_id: "refresh".into(),
                min_interval_ms: 15_000, // clamped to desktop 60_000 floor
                constraints: TaskConstraints::default(),
            },
            1_000,
        )
        .unwrap();
        host.register_sync(
            "acct-1",
            &SyncRegistration {
                task_id: "heavy".into(),
                min_interval_ms: 60_000,
                constraints: TaskConstraints::default(),
            },
            1_000,
        )
        .unwrap();
        // Relative delay_ms = 60_000 (due 61_000 - now 1_000), NOT raw timestamp!
        assert_eq!(host.timer().currently_armed, Some((60_000, 15_000)));

        // Coalesced timer fires early at 55,000 ms -> re-arms for remaining 6,000 ms!
        assert!(host.poll_due_wakes(55_000).is_empty());
        assert_eq!(host.timer().currently_armed, Some((6_000, 15_000)));

        // Offline / battery / low-power at 65,000 ms: tasks are past due but constraint-gated,
        // so timer MUST DISARM (never spin in the past!) and wait for on_power_change!
        let battery_low_power = PowerState {
            on_battery: true,
            low_power_mode: true,
            connected: true,
            metered_network: true,
        };
        assert!(host.on_power_change(battery_low_power, 65_000).is_empty());
        assert_eq!(host.timer().currently_armed, None);

        // Urgent one-shot outbox still runs under low-power mode when connected, and while
        // in-flight the timer stays disarmed (never spinning on in-flight task's due time!).
        host.request_sync(
            "acct-1",
            &OneShotSyncRequest {
                task_id: "outbox".into(),
                min_delay_ms: 0,
            },
            65_000,
        )
        .unwrap();
        let urgent = host.poll_due_wakes(65_000);
        assert_eq!(urgent.len(), 1);
        assert_eq!(urgent[0].task_id, "outbox");
        assert_eq!(host.timer().currently_armed, None);
        host.finish_invocation(&urgent[0], InvocationResult::Done, 65_100);

        // Laptop wakes on AC + unmetered -> immediately reconciles both heavy & refresh.
        let ac_unmetered = PowerState {
            on_battery: false,
            low_power_mode: false,
            connected: true,
            metered_network: false,
        };
        let resumed = host.on_power_change(ac_unmetered, 665_000);
        let ids: Vec<&str> = resumed.iter().map(|l| l.task_id.as_str()).collect();
        assert_eq!(ids, vec!["heavy", "refresh"]);
        for lease in &resumed {
            host.finish_invocation(lease, InvocationResult::Done, 666_000);
        }
        assert_eq!(host.timer().currently_armed, Some((60_000, 15_000)));

        // Snapshot round-trip preserves schedules across desktop relaunch.
        let snap = host.snapshot();
        let mut relaunched = DesktopBackgroundHost::from_snapshot(
            platform,
            decls,
            snap,
            RecordingTimer::default(),
            700_000,
        );
        assert_eq!(relaunched.timer().currently_armed, Some((26_000, 15_000)));

        let after_sleep = relaunched.on_system_resume(800_000);
        assert_eq!(after_sleep.len(), 2);

        let (_epoch, removed) = relaunched.sign_out("acct-1", 800_500);
        assert_eq!(removed.len(), 2);
        assert!(after_sleep
            .iter()
            .all(|l| !relaunched.is_invocation_authorized(l)));
        assert_eq!(relaunched.timer().currently_armed, None);
    }
}

#[test]
fn desktop_timer_never_disarms_while_unblocked_due_or_successor_work_remains() {
    let decls = vec![
        decl("t", BackgroundTaskKind::Refresh, TaskConstraints::default()),
        decl("u", BackgroundTaskKind::Refresh, TaskConstraints::default()),
    ];
    let mut host =
        DesktopBackgroundHost::new(DesktopPlatform::Linux, decls, RecordingTimer::default());

    // D6: One-shot requested again during its own run -> finish_invocation MUST arm delay 0!
    host.request_sync(
        "acct-1",
        &OneShotSyncRequest {
            task_id: "t".into(),
            min_delay_ms: 0,
        },
        1_000,
    )
    .unwrap();
    let run1 = host.poll_due_wakes(1_000);
    assert_eq!(run1.len(), 1);
    host.request_sync(
        "acct-1",
        &OneShotSyncRequest {
            task_id: "t".into(),
            min_delay_ms: 500,
        },
        1_000,
    )
    .unwrap();
    host.finish_invocation(&run1[0], InvocationResult::Done, 2_000);
    assert_eq!(host.timer().currently_armed, Some((0, 15_000)));
    let run2 = host.poll_due_wakes(2_000);
    assert_eq!(run2.len(), 1);
    host.finish_invocation(&run2[0], InvocationResult::Done, 2_100);
    assert_eq!(host.timer().currently_armed, None);

    // D7: Recurring task with in-flight successor -> finish_invocation MUST arm delay 0 (not disarm)!
    host.register_sync(
        "acct-1",
        &SyncRegistration {
            task_id: "t".into(),
            min_interval_ms: 3_600_000,
            constraints: TaskConstraints::default(),
        },
        10_000,
    )
    .unwrap();
    host.request_sync(
        "acct-1",
        &OneShotSyncRequest {
            task_id: "t".into(),
            min_delay_ms: 0,
        },
        10_000,
    )
    .unwrap();
    let rec1 = host.poll_due_wakes(10_000);
    assert_eq!(rec1.len(), 1);
    host.request_sync(
        "acct-1",
        &OneShotSyncRequest {
            task_id: "t".into(),
            min_delay_ms: 100,
        },
        10_100,
    )
    .unwrap();
    host.finish_invocation(&rec1[0], InvocationResult::Done, 10_500);
    assert_eq!(host.timer().currently_armed, Some((0, 15_000)));

    // D9: Task `u` becomes due while `t` is running; unregistering `t` MUST keep delay 0 armed for `u`!
    host.request_sync(
        "acct-1",
        &OneShotSyncRequest {
            task_id: "u".into(),
            min_delay_ms: 0,
        },
        11_000,
    )
    .unwrap();
    assert!(host.unregister_sync("t", 11_000));
    assert_eq!(host.timer().currently_armed, Some((0, 15_000)));
    let u_run = host.poll_due_wakes(11_000);
    assert_eq!(u_run.len(), 1);
    assert_eq!(u_run[0].task_id, "u");
}

#[test]
fn snapshot_rebase_incarnation_fencing_manifest_parity_linux_usb_pd_and_native_clock() {
    // 1. Nested app.schema.json constraints deserialize directly; android.charging never alters iOS slot.
    let raw_android_only = serde_json::json!({
        "id": "backup",
        "kind": "processing",
        "handler": "runBackup",
        "constraints": { "android": { "charging": true } }
    });
    let parsed_android: BackgroundTaskDeclaration =
        serde_json::from_value(raw_android_only).unwrap();
    assert_eq!(
        parsed_android
            .ios_physical_slot("com.example.app")
            .identifier,
        "com.example.app.processing.network"
    );
    let raw_ios_power = serde_json::json!({
        "id": "backup",
        "kind": "processing",
        "handler": "runBackup",
        "constraints": { "ios": { "requiresExternalPower": true } }
    });
    let parsed_ios: BackgroundTaskDeclaration = serde_json::from_value(raw_ios_power).unwrap();
    assert_eq!(
        parsed_ios.ios_physical_slot("com.example.app").identifier,
        "com.example.app.processing.network-power"
    );
    let long_id = "a".repeat(129);
    assert!(decl(
        &long_id,
        BackgroundTaskKind::Refresh,
        TaskConstraints::default()
    )
    .validate()
    .is_err());
    let strict_empty = AppBackgroundScheduler::new_strict(Target::Ios, "com.example.app", vec![]);
    assert!(strict_empty.schedules().is_empty());

    // 2. Snapshot restore rebinds changed task declarations and drops retired IDs.
    let v1_decls = vec![
        decl("a", BackgroundTaskKind::Refresh, TaskConstraints::default()),
        decl("b", BackgroundTaskKind::Refresh, TaskConstraints::default()),
    ];
    let mut v1 = AppBackgroundScheduler::new(Target::Ios, "com.example.app", v1_decls);
    v1.register_sync(
        "acct-1",
        &SyncRegistration {
            task_id: "a".into(),
            min_interval_ms: 60_000,
            constraints: TaskConstraints::default(),
        },
        1_000,
    )
    .unwrap();
    v1.register_sync(
        "acct-1",
        &SyncRegistration {
            task_id: "b".into(),
            min_interval_ms: 60_000,
            constraints: TaskConstraints::default(),
        },
        1_000,
    )
    .unwrap();
    let v1_snap = v1.snapshot_at(Some(1_000), None);
    let v2_decls = vec![
        decl(
            "a",
            BackgroundTaskKind::Processing,
            TaskConstraints {
                network: NetworkConstraint::Connected,
                ios: crate::IosTaskConstraints {
                    requires_external_power: true,
                },
                android: Default::default(),
            },
        ),
        decl("b", BackgroundTaskKind::Refresh, TaskConstraints::default()),
    ];
    let mut v2 = AppBackgroundScheduler::from_snapshot_at(
        Target::Ios,
        "com.example.app",
        v2_decls,
        v1_snap,
        Some(1_000),
        None,
    );
    assert_eq!(
        v2.schedules()["a"].slot_id,
        "com.example.app.processing.network-power"
    );
    let refresh_pick = v2
        .begin_slot_wake("com.example.app.refresh", 100_000, |_, _| true)
        .unwrap();
    assert_eq!(refresh_pick.task_id, "b");

    // 3. Stale lease from an earlier scheduler incarnation cannot expire or finish a fresh wake.
    let snap_mid = v2.snapshot_at(Some(100_000), None);
    let mut restored = AppBackgroundScheduler::from_snapshot_at(
        Target::Ios,
        "com.example.app",
        vec![decl(
            "b",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        )],
        snap_mid,
        Some(100_000),
        None,
    );
    let fresh_lease = restored
        .begin_slot_wake("com.example.app.refresh", 100_000, |_, _| true)
        .unwrap();
    assert_eq!(fresh_lease.invocation_id, refresh_pick.invocation_id);
    assert_ne!(fresh_lease, refresh_pick);
    assert!(!restored.expire_invocation(&refresh_pick));
    assert!(restored.is_invocation_authorized(&fresh_lease));
    restored.finish_invocation(&refresh_pick, InvocationResult::Done, 101_000, 30_000);
    assert!(restored.is_invocation_authorized(&fresh_lease));

    // 4. Desktop snapshot across a reboot (boottime resets from 10 days to 5s) rebases cleanly.
    let mut desk = DesktopBackgroundHost::new(
        DesktopPlatform::Linux,
        vec![decl(
            "sync",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        )],
        RecordingTimer::default(),
    );
    desk.register_sync(
        "acct-1",
        &SyncRegistration {
            task_id: "sync".into(),
            min_interval_ms: 60_000,
            constraints: TaskConstraints::default(),
        },
        864_000_000,
    )
    .unwrap();
    desk.request_sync(
        "acct-1",
        &OneShotSyncRequest {
            task_id: "sync".into(),
            min_delay_ms: 5_000,
        },
        864_000_000,
    )
    .unwrap();
    let reboot_snap = desk.snapshot_at(864_000_000, Some(1_700_000_000_000));
    let rebooted = DesktopBackgroundHost::from_snapshot_at(
        DesktopPlatform::Linux,
        vec![decl(
            "sync",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        )],
        reboot_snap,
        RecordingTimer::default(),
        5_000,
        Some(1_700_000_002_000),
    );
    assert_eq!(rebooted.timer().currently_armed, Some((3_000, 15_000)));

    // Same-boot snapshot without prior wall_ms restored with wall_ms keeps exact deadline,
    // orphaned mid-wake successor folds into one_shot_due_ms, and strict empty restore drops tasks.
    let same_boot_snap = desk.snapshot_at(864_000_000, None);
    let same_boot_restored = DesktopBackgroundHost::from_snapshot_at(
        DesktopPlatform::Linux,
        vec![decl(
            "sync",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        )],
        same_boot_snap.clone(),
        RecordingTimer::default(),
        864_003_000,
        Some(1_700_000_003_000),
    );
    assert_eq!(
        same_boot_restored.timer().currently_armed,
        Some((2_000, 15_000))
    );

    let mut strict_empty_restored = DesktopBackgroundHost::from_snapshot_strict_at(
        DesktopPlatform::Linux,
        vec![],
        same_boot_snap,
        RecordingTimer::default(),
        864_003_000,
        None,
    );
    assert!(strict_empty_restored.scheduler().schedules().is_empty());
    assert_eq!(strict_empty_restored.timer().currently_armed, None);
    assert!(strict_empty_restored
        .request_sync(
            "acct-1",
            &OneShotSyncRequest {
                task_id: "sync".into(),
                min_delay_ms: 0,
            },
            864_003_000,
        )
        .is_err());

    let mut mid_wake_sched = AppBackgroundScheduler::new(
        Target::Ios,
        "com.example.app",
        vec![decl(
            "sync",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        )],
    );
    mid_wake_sched
        .register_sync(
            "acct-1",
            &SyncRegistration {
                task_id: "sync".into(),
                min_interval_ms: 86_400_000,
                constraints: TaskConstraints::default(),
            },
            10_000,
        )
        .unwrap();
    let _in_flight = mid_wake_sched
        .begin_slot_wake("com.example.app.refresh", 86_410_000, |_, _| true)
        .unwrap();
    mid_wake_sched
        .request_sync(
            "acct-1",
            &OneShotSyncRequest {
                task_id: "sync".into(),
                min_delay_ms: 0,
            },
            86_410_000,
        )
        .unwrap();
    let crashed_snap = mid_wake_sched.snapshot_at(Some(86_410_000), None);
    let recovered = AppBackgroundScheduler::from_snapshot_at(
        Target::Ios,
        "com.example.app",
        vec![decl(
            "sync",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        )],
        crashed_snap,
        Some(86_410_000),
        None,
    );
    let rec_entry = recovered.schedules().get("sync").unwrap();
    assert_eq!(rec_entry.one_shot_due_ms, Some(86_410_000));
    assert_eq!(rec_entry.successor_one_shot_due_ms, None);

    // 5. Linux power supply classifier recognizes USB_PD external power and ignores Device batteries.
    assert!(!crate::desktop::classify_linux_power_supplies([
        ("System", "Battery", false),
        ("System", "USB_PD", true),
        ("Device", "Battery", false),
    ]));
    assert!(crate::desktop::classify_linux_power_supplies([
        ("System", "Battery", false),
        ("System", "USB_PD", false),
    ]));

    // 6. NativeBackgroundHost shares one app scheduler across scene handles and settles one-shots.
    let mut h1 = crate::native::NativeBackgroundHost::new(
        1,
        1,
        crate::native::HeadlessWakeBudget::default(),
    );
    let mut h2 = crate::native::NativeBackgroundHost::with_shared_scheduler(
        2,
        1,
        h1.shared_scheduler(),
        crate::native::HeadlessWakeBudget::default(),
    );
    h1.set_now_ms(1_000);
    h1.request_sync(
        "acct-1",
        OneShotSyncRequest {
            task_id: "outbox".into(),
            min_delay_ms: 60_000,
        },
    )
    .unwrap();
    h1.destroy();
    h2.set_now_ms(51_000);
    h2.request_sync(
        "acct-1",
        OneShotSyncRequest {
            task_id: "outbox".into(),
            min_delay_ms: 20_000,
        },
    )
    .unwrap();
    // Earliest deadline is 61_000 (not 71_000): refused at 60_000, admitted once at 61_000, settled.
    h2.set_now_ms(60_000);
    assert!(h2.run_headless_wake("outbox", 1, 10, None).is_err());
    h2.set_now_ms(61_000);
    assert!(matches!(
        h2.run_headless_wake("outbox", 1, 10, None).unwrap(),
        crate::native::WakeOutcome::Drained { drained_count: 1 }
    ));
    assert!(h2.run_headless_wake("outbox", 1, 10, None).is_err());

    // 7. NativeBackgroundHost honors clock == 0 (no silent advance) and settles only the requested task on a shared slot.
    let mut shared_slot = crate::native::NativeBackgroundHost::for_target(
        3,
        1,
        Target::Ios,
        vec![
            decl("a", BackgroundTaskKind::Refresh, TaskConstraints::default()),
            decl("b", BackgroundTaskKind::Refresh, TaskConstraints::default()),
        ],
        crate::native::HeadlessWakeBudget::default(),
    );
    shared_slot
        .request_sync(
            "acct-1",
            OneShotSyncRequest {
                task_id: "a".into(),
                min_delay_ms: 10_000,
            },
        )
        .unwrap();
    shared_slot
        .request_sync(
            "acct-1",
            OneShotSyncRequest {
                task_id: "b".into(),
                min_delay_ms: 10_000,
            },
        )
        .unwrap();
    // At t == 0, delayed tasks must be refused (never silently advanced).
    assert!(shared_slot.run_headless_wake("b", 1, 10, None).is_err());
    shared_slot.set_now_ms(10_000);
    assert!(matches!(
        shared_slot.run_headless_wake("b", 1, 10, None).unwrap(),
        crate::native::WakeOutcome::Drained { drained_count: 1 }
    ));
    // Task "b" settled and removed; sibling "a" on the same physical slot remains untouched!
    assert_eq!(shared_slot.active_task_ids(), vec!["a".to_string()]);

    // 8. Different boot_id with LARGER uptime still rebases via wall elapsed time, while same
    //    boot_id with wall jump preserves monotonic deadline; begin_task_wake never mutates slot_cursors.
    let mut boot_host = DesktopBackgroundHost::new(
        DesktopPlatform::Linux,
        vec![decl(
            "sync",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        )],
        RecordingTimer::default(),
    );
    boot_host
        .request_sync(
            "acct-1",
            &OneShotSyncRequest {
                task_id: "sync".into(),
                min_delay_ms: 7_200_000, // due at uptime 1h + 2h = 3h
            },
            3_600_000,
        )
        .unwrap();
    let boot_snap =
        boot_host.snapshot_with_boot(3_600_000, Some(1_700_000_000_000), Some("boot-1".into()));
    let rebooted_higher_uptime = DesktopBackgroundHost::from_snapshot_with_boot_at(
        DesktopPlatform::Linux,
        vec![decl(
            "sync",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        )],
        true,
        boot_snap.clone(),
        RecordingTimer::default(),
        4_200_000,               // 1h10m uptime on new boot (> old 1h uptime!)
        Some(1_700_036_000_000), // 10h wall later -> expired immediately!
        Some("boot-2"),
    );
    assert_eq!(
        rebooted_higher_uptime.timer().currently_armed,
        Some((0, 15_000))
    );
    let same_boot_wall_jump = DesktopBackgroundHost::from_snapshot_with_boot_at(
        DesktopPlatform::Linux,
        vec![decl(
            "sync",
            BackgroundTaskKind::Refresh,
            TaskConstraints::default(),
        )],
        true,
        boot_snap,
        RecordingTimer::default(),
        4_200_000,
        Some(1_700_036_000_000),
        Some("boot-1"),
    );
    assert_eq!(
        same_boot_wall_jump.timer().currently_armed,
        Some((6_600_000, 15_000))
    );

    let mut rr_sched = AppBackgroundScheduler::new(
        Target::Ios,
        "com.example.rr",
        vec![
            decl("a", BackgroundTaskKind::Refresh, TaskConstraints::default()),
            decl("b", BackgroundTaskKind::Refresh, TaskConstraints::default()),
            decl("c", BackgroundTaskKind::Refresh, TaskConstraints::default()),
        ],
    );
    for id in ["a", "b", "c"] {
        rr_sched
            .register_sync(
                "acct-1",
                &SyncRegistration {
                    task_id: id.into(),
                    min_interval_ms: 60_000,
                    constraints: TaskConstraints::default(),
                },
                10_000,
            )
            .unwrap();
    }
    let l_a1 = rr_sched.begin_task_wake("a", 80_000).unwrap();
    rr_sched.finish_invocation(&l_a1, InvocationResult::Done, 80_000, 30_000);
    // Explicit wake on "a" did not set slot cursor; general slot wakes alternate b -> c without starving c.
    let l_b = rr_sched
        .begin_slot_wake("com.example.rr.refresh", 80_000, |_, _| true)
        .unwrap();
    assert_eq!(l_b.task_id, "b");
    rr_sched.finish_invocation(&l_b, InvocationResult::Done, 80_000, 30_000);
    let l_a2 = rr_sched.begin_task_wake("a", 150_000).unwrap();
    rr_sched.finish_invocation(&l_a2, InvocationResult::Done, 150_000, 30_000);
    let l_c = rr_sched
        .begin_slot_wake("com.example.rr.refresh", 150_000, |_, _| true)
        .unwrap();
    assert_eq!(l_c.task_id, "c");
}
