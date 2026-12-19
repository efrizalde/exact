use crate::*;
use exact_grants::Origin;
use exact_module_door::lease::HostCoordinatorRegistry;
use exact_module_door::{Binding, CallOrigin, ModuleDoor, PermissionState, SessionGrants};
use exact_module_doubles::{L1SessionHost, ReducerInput};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn durable_background_sync_and_transfers_survive_crash_relaunch_without_reemission() {
    schema().validate().unwrap();
    let mut grants = SessionGrants::default();
    grants.allow_capability("background.sync");
    grants.allow_capability("background.transfer");
    grants.allow_url_origin("net.fetch", Origin::new("https", "uploads.example", 443));

    let mut door = ModuleDoor::new(1, 1, Target::Ios, vec![schema()], grants, false).unwrap();
    door.bind_package(
        PACKAGE_ID,
        "default",
        Binding::Double,
        BTreeSet::from(["sync".into(), "transfer".into()]),
        true,
        PermissionState::Granted,
    )
    .unwrap();
    let mut coords = HostCoordinatorRegistry::default();
    let mut host = L1SessionHost::new(PACKAGE_ID, "default", Binding::Double, BackgroundReducer);

    // Register sync + unregisterSync.
    host.call(
        &mut door,
        &mut coords,
        "registerSync",
        BTreeMap::from([
            ("taskId".into(), json!("nightly-backup")),
            ("minIntervalMs".into(), json!(60_000)),
        ]),
        1,
        CallOrigin::App,
        false,
        true,
        None,
    )
    .unwrap();
    assert_eq!(
        registered_sync_ids(&host.state.durable).get("nightly-backup"),
        Some(&60_000)
    );

    // Enqueue durable transfer.
    let (ctx, _) = host
        .call(
            &mut door,
            &mut coords,
            "enqueueTransfer",
            BTreeMap::from([
                ("transferId".into(), json!("up-42")),
                ("url".into(), json!("https://uploads.example/blob/42")),
            ]),
            1,
            CallOrigin::App,
            false,
            true,
            None,
        )
        .unwrap();
    assert_eq!(host.durable_emitted.len(), 1);
    host.apply_input(
        &mut door,
        &mut coords,
        ReducerInput::DurableResult {
            durable_op_id: ctx.request_id,
            idempotency_key: "transfer:up-42".into(),
            ok: true,
            payload: json!({"bytesTransferred": 4096}),
        },
    )
    .unwrap();

    // Crash and relaunch: durable sync task and transfer receipt survive!
    host.crash_and_relaunch();
    assert!(registered_sync_ids(&host.state.durable).contains_key("nightly-backup"));
    assert_eq!(
        host.state.durable["completedTransfers"]["transfer:up-42"]["bytesTransferred"],
        json!(4096)
    );

    // Replay same transferId after crash -> idempotent, zero duplicate DurableIntent emission!
    let (_ctx2, _) = host
        .call(
            &mut door,
            &mut coords,
            "enqueueTransfer",
            BTreeMap::from([
                ("transferId".into(), json!("up-42")),
                ("url".into(), json!("https://uploads.example/blob/42")),
            ]),
            1,
            CallOrigin::App,
            false,
            true,
            None,
        )
        .unwrap();
    assert_eq!(host.durable_emitted.len(), 1);
}

#[test]
fn seeded_redirect_hop_outside_net_fetch_grant_is_refused() {
    let mut grants = SessionGrants::default();
    grants.allow_url_origin("net.fetch", Origin::new("https", "api.example", 443));
    grants.allow_url_origin("net.fetch", Origin::new("https", "cdn.example", 443));

    assert!(validate_redirect_chain(
        &grants,
        &["https://api.example/file", "https://cdn.example/blob"]
    )
    .is_ok());

    // Seeded redirect attack: hop 1 escapes to ungranted origin -> refused!
    let err = validate_redirect_chain(
        &grants,
        &["https://api.example/file", "https://attacker.example/steal"],
    )
    .unwrap_err();
    assert!(
        matches!(err, BackgroundError::RedirectGrantDenied { hop: 1, .. }),
        "{err:?}"
    );
}

#[test]
fn native_background_trace_parity_bounded_wake_expiration_sign_out_and_web_refusal() {
    use crate::native::{
        DoorCallOutcome, HeadlessWakeBudget, NativeBackgroundHost, WakeOutcome,
        WEB_DECLARED_REFUSAL,
    };
    use exact_module_door::DoorError;
    use exact_module_doubles::{compare_door_traces, L0Interpreter};
    use exact_module_schema::support::{DeclaredSupportStatus, HostSupportTable};

    // L0 schema evaluation agrees with bool result for registerSync.
    let l0 = L0Interpreter::new(schema());
    assert!(matches!(
        l0.evaluate_operation("registerSync").unwrap(),
        exact_module_doubles::L0Outcome::Value(Json::Bool(false))
    ));

    // Web target is an explicit schema-declared refusal (LLP 1209.003 D1 row 7).
    let support = HostSupportTable::generate(&[&schema()]).unwrap();
    let web_row = support
        .lookup(PACKAGE_ID, "default", "sync", Target::Web)
        .unwrap();
    assert_eq!(
        web_row.status,
        DeclaredSupportStatus::DeclaredRefusal {
            reason: WEB_DECLARED_REFUSAL.into()
        }
    );
    let mut web_grants = SessionGrants::default();
    web_grants.allow_capability("background.sync");
    let mut web_door =
        ModuleDoor::new(9, 1, Target::Web, vec![schema()], web_grants, false).unwrap();
    let web_bind_err = web_door
        .bind_package(
            PACKAGE_ID,
            "default",
            Binding::Real,
            BTreeSet::from(["sync".into()]),
            true,
            PermissionState::Granted,
        )
        .unwrap_err();
    assert!(
        matches!(web_bind_err, DoorError::ProviderFallbackRefused { .. }),
        "{web_bind_err:?}"
    );
    web_door
        .bind_package(
            PACKAGE_ID,
            "default",
            Binding::Double,
            BTreeSet::from(["sync".into()]),
            true,
            PermissionState::Granted,
        )
        .unwrap();
    let mut web_coords = HostCoordinatorRegistry::default();
    let web_call_err = web_door
        .admit_call(
            &mut web_coords,
            PACKAGE_ID,
            "registerSync",
            &BTreeMap::from([
                ("taskId".into(), json!("web-nope")),
                ("minIntervalMs".into(), json!(60_000)),
            ]),
            1,
            CallOrigin::App,
            false,
            true,
            false,
            None,
            None,
        )
        .unwrap_err();
    assert!(
        matches!(web_call_err, DoorError::DeclaredRefusal { .. }),
        "{web_call_err:?}"
    );

    // L1 double vs Real door-alphabet trace parity on iOS (LLP 1172.008 E12).
    let mut grants = SessionGrants::default();
    grants.allow_capability("background.sync");

    let mut door_l1 =
        ModuleDoor::new(1, 1, Target::Ios, vec![schema()], grants.clone(), false).unwrap();
    door_l1
        .bind_package(
            PACKAGE_ID,
            "default",
            Binding::Double,
            BTreeSet::from(["sync".into()]),
            true,
            PermissionState::Granted,
        )
        .unwrap();
    let mut coords_l1 = HostCoordinatorRegistry::default();
    let mut host_l1 = L1SessionHost::new(PACKAGE_ID, "default", Binding::Double, BackgroundReducer);

    let mut door_real = ModuleDoor::new(2, 1, Target::Ios, vec![schema()], grants, false).unwrap();
    door_real
        .bind_package(
            PACKAGE_ID,
            "default",
            Binding::Real,
            BTreeSet::from(["sync".into()]),
            true,
            PermissionState::Granted,
        )
        .unwrap();
    let mut coords_real = HostCoordinatorRegistry::default();
    let mut host_real = NativeBackgroundHost::new(2, 1, HeadlessWakeBudget::default());

    let reg_args = BTreeMap::from([
        ("taskId".into(), json!("notes.outbox.drain")),
        ("minIntervalMs".into(), json!(60_000)),
    ]);
    host_l1
        .call(
            &mut door_l1,
            &mut coords_l1,
            "registerSync",
            reg_args.clone(),
            1,
            CallOrigin::App,
            false,
            true,
            None,
        )
        .unwrap();
    assert_eq!(
        host_real
            .call_through_door(
                &mut door_real,
                &mut coords_real,
                "acct-1",
                "registerSync",
                reg_args,
                1,
                CallOrigin::App,
            )
            .unwrap(),
        DoorCallOutcome::Settled(json!(true), vec![])
    );

    let unreg_args = BTreeMap::from([("taskId".into(), json!("notes.outbox.drain"))]);
    host_l1
        .call(
            &mut door_l1,
            &mut coords_l1,
            "unregisterSync",
            unreg_args.clone(),
            1,
            CallOrigin::App,
            false,
            true,
            None,
        )
        .unwrap();
    assert_eq!(
        host_real
            .call_through_door(
                &mut door_real,
                &mut coords_real,
                "acct-1",
                "unregisterSync",
                unreg_args,
                1,
                CallOrigin::App,
            )
            .unwrap(),
        DoorCallOutcome::Settled(json!(true), vec![])
    );
    compare_door_traces(door_l1.trace(), door_real.trace()).unwrap();

    // Verify Admission::Queued is preserved without executing edge work while scheduler is held.
    let (held_ctx, _) = door_real
        .admit_call(
            &mut coords_real,
            PACKAGE_ID,
            "registerSync",
            &BTreeMap::from([
                ("taskId".into(), json!("holder")),
                ("minIntervalMs".into(), json!(60_000)),
            ]),
            10,
            CallOrigin::App,
            false,
            true,
            false,
            None,
            None,
        )
        .unwrap();
    let queued = host_real
        .call_through_door(
            &mut door_real,
            &mut coords_real,
            "acct-1",
            "registerSync",
            BTreeMap::from([
                ("taskId".into(), json!("must-wait")),
                ("minIntervalMs".into(), json!(60_000)),
            ]),
            11,
            CallOrigin::App,
        )
        .unwrap();
    assert!(matches!(queued, DoorCallOutcome::Queued { .. }));
    assert!(!host_real.active_task_ids().contains(&"must-wait".into()));
    let woken = door_real
        .deliver_reply(&mut coords_real, held_ctx.request_id, &Ok(json!(true)))
        .unwrap();
    assert!(host_real
        .drain_woken(&mut door_real, &mut coords_real, woken)
        .is_empty());
    assert!(host_real.active_task_ids().contains(&"must-wait".into()));

    // Headless wake budget + OS expiration recording Unknown + sign-out fencing + two-session isolation.
    let mut sess_a = NativeBackgroundHost::new(
        10,
        1,
        HeadlessWakeBudget {
            max_duration_ms: 5_000,
            max_items: 4,
        },
    );
    let mut sess_b = NativeBackgroundHost::new(20, 1, HeadlessWakeBudget::default());
    assert_ne!(
        sess_a.scoped_task_id("outbox"),
        sess_b.scoped_task_id("outbox")
    );

    let mk_reg = |id: &str| SyncRegistration {
        task_id: id.into(),
        min_interval_ms: 30_000,
        constraints: TaskConstraints::default(),
    };
    sess_a.register_sync("acct-1", mk_reg("drain-1")).unwrap();
    sess_a.register_sync("acct-2", mk_reg("drain-2")).unwrap();
    sess_b.register_sync("acct-1", mk_reg("drain-b")).unwrap();

    // OS expiration stops cleanly and records Unknown (LLP 1192 D4).
    sess_a.advance_clock_to_due("drain-1");
    assert_eq!(
        sess_a
            .run_headless_wake("drain-1", 5, 500, Some(2))
            .unwrap(),
        WakeOutcome::Unknown {
            reason: "os-expiration".into(),
            drained_before_stop: 2,
            interrupted_items: 3,
        }
    );
    // Budget cap stops cleanly before exceeding max_items.
    sess_a.advance_clock_to_due("drain-1");
    assert_eq!(
        sess_a.run_headless_wake("drain-1", 10, 500, None).unwrap(),
        WakeOutcome::BudgetExhausted {
            drained_count: 4,
            remaining_items: 6,
        }
    );
    // Sign-out cancels acct-1 only in sess_a; acct-2 in sess_a and sess_b stay intact.
    assert_eq!(sess_a.cancel_account_schedules("acct-1").unwrap(), 1);
    assert_eq!(sess_a.active_task_ids(), vec!["drain-2".to_string()]);
    assert_eq!(sess_b.active_task_ids(), vec!["drain-b".to_string()]);

    sess_a.destroy();
    assert!(sess_a.is_destroyed());
    assert_eq!(
        sess_a.run_headless_wake("drain-2", 1, 100, None),
        Err(BackgroundError::Destroyed)
    );
    sess_b.advance_clock_to_due("drain-b");
    assert_eq!(
        sess_b.run_headless_wake("drain-b", 3, 100, None).unwrap(),
        WakeOutcome::Drained { drained_count: 3 }
    );
    sess_b.destroy();
}

/// The check a headless wake must pass: OS expiration after two items stops the drain and
/// records `Unknown` for the four interrupted items (LLP 1192 D4).
fn refuses_swallowed_expiration(
    mut wake: impl FnMut(usize, u64, Option<usize>) -> crate::native::WakeOutcome,
) -> Result<(), &'static str> {
    match wake(6, 100, Some(2)) {
        crate::native::WakeOutcome::Unknown {
            drained_before_stop: 2,
            interrupted_items: 4,
            ..
        } => Ok(()),
        _ => Err("OS expiration was swallowed instead of recording Unknown"),
    }
}

#[test]
fn seeded_swallowing_os_expiration_is_refused() {
    use crate::native::{HeadlessWakeBudget, NativeBackgroundHost, WakeOutcome};

    let mut host = NativeBackgroundHost::new(1, 1, HeadlessWakeBudget::default());
    host.register_sync(
        "acct-1",
        SyncRegistration {
            task_id: "notes-sync".into(),
            min_interval_ms: 30_000,
            constraints: TaskConstraints::default(),
        },
    )
    .unwrap();
    host.advance_clock_to_due("notes-sync");
    assert_eq!(
        refuses_swallowed_expiration(|items, ms, expired| host
            .run_headless_wake("notes-sync", items, ms, expired)
            .unwrap()),
        Ok(())
    );
    // Seeded double: drains every item and ignores the OS expiration signal.
    let swallowing = |items: usize, _ms: u64, _expired: Option<usize>| WakeOutcome::Drained {
        drained_count: items,
    };
    assert_eq!(
        refuses_swallowed_expiration(swallowing),
        Err("OS expiration was swallowed instead of recording Unknown")
    );
}

/// The text of `src` from `start` up to the next `end`.
fn source_region<'a>(src: &'a str, start: &str, end: &str) -> &'a str {
    let from = src
        .find(start)
        .unwrap_or_else(|| panic!("missing {start:?}"));
    let len = src[from..]
        .find(end)
        .unwrap_or_else(|| panic!("missing {end:?} after {start:?}"));
    &src[from..from + len]
}

/// Whether every needle occurs in `hay`, each after the one before it.
fn in_order(hay: &str, needles: &[&str]) -> bool {
    let mut at = 0;
    needles.iter().all(|needle| match hay[at..].find(needle) {
        Some(offset) => {
            at += offset + needle.len();
            true
        }
        None => false,
    })
}

/// iOS registrations are written atomically to a file before submit, cold wakes check
/// durable `accountPartitionEpoch` and persisted registrations under `store.exclusive`,
/// `unregisterSync` removes records before reconciling, `cancelSchedules` bumps durable
/// `accountPartitionEpoch` before removing schedules, and scene `destroy()` releases only
/// the scene lease without canceling app-owned schedules (`LLP 1266.003`).
fn ios_registration_is_durable_and_fenced(src: &str) -> Result<(), &'static str> {
    if src.contains("UserDefaults") || !src.contains("try data.write(to: file, options: [.atomic])")
    {
        return Err("registrations are not written atomically to a file");
    }
    let register = source_region(
        src,
        "  public func registerSync(_ request: ExactBackgroundSyncRequest) throws {",
        "  public func requestSync(_ request: ExactBackgroundOneShotRequest) throws {",
    );
    if !in_order(
        register,
        &[
            "store.exclusive {",
            "try store.save(registration)",
            "try submitSlotLocked(",
        ],
    ) {
        return Err("register submits before persisting the registration");
    }
    let unregister = source_region(
        src,
        "  public func unregisterSync(taskId: String) throws -> Bool {",
        "  public func cancelSchedules(forAccount accountId: String) throws -> Int {",
    );
    let sign_out = source_region(
        src,
        "  public func cancelSchedules(forAccount accountId: String) throws -> Int {",
        "  public func handleSystemWake(",
    );
    if !in_order(
        unregister,
        &[
            "store.exclusive {",
            "try store.remove(taskId: taskId)",
            "submitSlotLocked(",
        ],
    ) || !in_order(
        sign_out,
        &[
            "store.exclusive {",
            "store.bumpAccountEpoch(accountId: accountId)",
            "store.remove(taskId: reg.request.taskId)",
        ],
    ) {
        return Err("unregister or sign-out cancels without deleting the persisted record");
    }
    let wake = source_region(
        src,
        "  func handleWake(\n    slotIdentifier:",
        "  private func settleAfterWake",
    );
    if wake.contains("defaultAccountId") || wake.contains("ExactBackgroundSyncRequest(") {
        return Err("cold wake falls back to a default registration");
    }
    if !in_order(
        wake,
        &[
            "store.exclusive {",
            "try? store.loadAll()",
            "isAccountRegistrationCurrentLocked(reg)",
            "saveSlotCursor(",
        ],
    ) {
        return Err("cold wake runs without epoch check or persistent round-robin cursor");
    }
    if !in_order(
        source_region(src, "public func claim<T>", "public func isCurrent()"),
        &[
            "try store.exclusive {",
            "loadAccountEpoch(accountId: accountId)) == accountPartitionEpoch",
            "try? store.load(taskId: taskId)",
            "persisted.token == registrationToken",
            "return try claim()",
        ],
    ) {
        return Err("the wake drains without checking its registration is still current");
    }
    let destroy = source_region(src, "  public func destroy() {", "\n}\n");
    if destroy.contains("scheduler.cancel(") || destroy.contains("store.remove(") {
        return Err("scene destroy cancels app-owned background schedules");
    }
    Ok(())
}

/// Android schedules are app-owned, persisted before WorkManager enqueue and restored on failure,
/// enforce initial delay + idempotent `registerSync`, bump durable `accountPartitionEpoch` on
/// sign-out, observe WorkManager enqueue results, and never cancel app-owned schedules on scene
/// `destroy()` (`LLP 1266.003`).
fn android_destroy_cancels_only_owned_work(src: &str) -> Result<(), &'static str> {
    let register = source_region(
        src,
        "fun registerSync(request: ExactBackgroundSyncRequest)",
        "fun unregisterSync(taskId",
    );
    if !in_order(
        register,
        &[
            "synchronized(owners) {",
            "if (priorAccount == request.accountId && priorSpec == specString)",
            ".setInitialDelay(periodMs, TimeUnit.MILLISECONDS)",
            ".putString(accountKey(request.taskId), request.accountId)",
            "enqueueUniquePeriodicWork(",
        ],
    ) {
        return Err("owner or idempotent initial-delay check is missing before enqueue");
    }
    let request_sync = source_region(
        src,
        "fun requestSync(request: ExactBackgroundOneShotRequest)",
        "fun registerSync(request: ExactBackgroundSyncRequest)",
    );
    if !in_order(
        request_sync,
        &[
            "try {",
            "scheduler.enqueueUniqueOneTimeWork(",
            "} catch (failure: Throwable) {",
            "putPrior(restoreOneShot, request.taskId, prior)",
            "if (!restoreOneShot.commit()) {",
            "throw failure",
        ],
    ) {
        return Err("a failed enqueue leaves the new owner on record");
    }
    if !in_order(
        register,
        &[
            "try {",
            "scheduler.enqueueUniquePeriodicWork(",
            "} catch (failure: Throwable) {",
            "putPrior(restore, request.taskId, prior)",
            "if (!restore.commit()) {",
            "throw failure",
        ],
    ) {
        return Err("a failed enqueue leaves the new owner on record");
    }
    if !src.contains("awaitResult(workManager().enqueueUniquePeriodicWork(name, policy, work))") {
        return Err("the enqueue's result is not observed");
    }
    let sign_out = source_region(
        src,
        "fun cancelAccountSchedules(accountId: String)",
        "fun accountPartitionEpoch",
    );
    if !in_order(
        sign_out,
        &[
            "ExactOutboxWakeWorker.epochKey(accountId)",
            "commitOrThrow(owners.edit().putLong(epochKey, nextEpoch))",
            "scheduler.cancelAllWorkByTag(ExactBackgroundSession.accountTag(accountId))",
        ],
    ) {
        return Err("sign-out does not bump durable accountPartitionEpoch before cancel");
    }
    let destroy = source_region(src, "    fun destroy() {", "companion object");
    if destroy.contains("cancelAllWorkByTag") || destroy.contains("cancelUniqueWork") {
        return Err("scene destroy cancels app-owned WorkManager schedules");
    }
    if src.contains("inflight:") {
        return Err("Android persisted an in-flight flag to SharedPreferences");
    }
    Ok(())
}

#[test]
fn seeded_default_cold_wake_and_cross_session_cancel_are_refused() {
    let swift_combined = format!(
        "{}\n{}",
        include_str!("../swift/ExactBackgroundStore.swift"),
        include_str!("../swift/ExactBackground.swift")
    );
    let swift = swift_combined.as_str();
    let kotlin = include_str!("../android/ExactBackground.kt");
    assert_eq!(ios_registration_is_durable_and_fenced(swift), Ok(()));
    assert_eq!(android_destroy_cancels_only_owned_work(kotlin), Ok(()));

    let seed = |src: &str, from: &str, to: &str| {
        assert!(src.contains(from), "seed anchor missing: {from:?}");
        src.replacen(from, to, 1)
    };

    // Seeded: iOS register submits before persisting the registration.
    let late_save = seed(swift, "      try store.save(registration)\n", "");
    assert_eq!(
        ios_registration_is_durable_and_fenced(&late_save),
        Err("register submits before persisting the registration")
    );
    // Seeded: iOS wake drops epoch check.
    let no_epoch = seed(
        swift,
        "guard try isAccountRegistrationCurrentLocked(reg) else { continue }",
        "let _ = reg",
    );
    assert_eq!(
        ios_registration_is_durable_and_fenced(&no_epoch),
        Err("cold wake runs without epoch check or persistent round-robin cursor")
    );
    // Seeded: iOS claim skips persisted token check.
    let unauthorized = seed(swift, "persisted.token == registrationToken,", "true,");
    assert_eq!(
        ios_registration_is_durable_and_fenced(&unauthorized),
        Err("the wake drains without checking its registration is still current")
    );
    // Seeded: non-atomic write.
    let non_atomic = seed(swift, "options: [.atomic]", "options: []");
    assert_eq!(
        ios_registration_is_durable_and_fenced(&non_atomic),
        Err("registrations are not written atomically to a file")
    );
    // Seeded: unregister skips record removal.
    let kept_record = seed(swift, "      try store.remove(taskId: taskId)\n", "");
    assert_eq!(
        ios_registration_is_durable_and_fenced(&kept_record),
        Err("unregister or sign-out cancels without deleting the persisted record")
    );
    // Seeded: scene destroy cancels app-owned schedules.
    let ios_canceling_destroy = seed(
        swift,
        "  public func destroy() {\n    lock.withLock { destroyed = true }\n  }",
        "  public func destroy() {\n    lock.withLock { destroyed = true }\n    scheduler.cancel(taskRequestWithIdentifier: \"x\")\n  }",
    );
    assert_eq!(
        ios_registration_is_durable_and_fenced(&ios_canceling_destroy),
        Err("scene destroy cancels app-owned background schedules")
    );

    // Seeded: Android scene destroy cancels app-owned WorkManager work.
    let android_canceling_destroy = seed(
        kotlin,
        "    fun destroy() {\n        rwLock.write { destroyed = true }\n    }",
        "    fun destroy() {\n        rwLock.write { destroyed = true }\n        scheduler.cancelAllWorkByTag(\"x\")\n    }",
    );
    assert_eq!(
        android_destroy_cancels_only_owned_work(&android_canceling_destroy),
        Err("scene destroy cancels app-owned WorkManager schedules")
    );
    // Seeded: a failed enqueue keeps the new state on record.
    let kept_owner = seed(
        kotlin,
        "                putPrior(restore, request.taskId, prior)\n",
        "",
    );
    assert_eq!(
        android_destroy_cancels_only_owned_work(&kept_owner),
        Err("a failed enqueue leaves the new owner on record")
    );
    // Seeded: the enqueue is fire-and-forget.
    let unobserved = seed(
        kotlin,
        "awaitResult(workManager().enqueueUniquePeriodicWork(name, policy, work))",
        "workManager().enqueueUniquePeriodicWork(name, policy, work)",
    );
    assert_eq!(
        android_destroy_cancels_only_owned_work(&unobserved),
        Err("the enqueue's result is not observed")
    );
    // Seeded: periodic work drops its initial delay.
    let no_delay = seed(
        kotlin,
        "                .setInitialDelay(periodMs, TimeUnit.MILLISECONDS)\n",
        "",
    );
    assert_eq!(
        android_destroy_cancels_only_owned_work(&no_delay),
        Err("owner or idempotent initial-delay check is missing before enqueue")
    );
    // Seeded: sign-out skips bumping durable accountPartitionEpoch.
    let no_epoch_bump = seed(
        kotlin,
        "        commitOrThrow(owners.edit().putLong(epochKey, nextEpoch))\n",
        "",
    );
    assert_eq!(
        android_destroy_cancels_only_owned_work(&no_epoch_bump),
        Err("sign-out does not bump durable accountPartitionEpoch before cancel")
    );
}

#[test]
fn queued_calls_run_once_when_woken_and_cancelled_calls_never_run() {
    use crate::native::{DoorCallOutcome, HeadlessWakeBudget, NativeBackgroundHost};
    use exact_module_door::DoorTraceEvent;

    let mut grants = SessionGrants::default();
    grants.allow_capability("background.sync");
    let mut door = ModuleDoor::new(1, 1, Target::Ios, vec![schema()], grants, false).unwrap();
    door.bind_package(
        PACKAGE_ID,
        "default",
        Binding::Real,
        BTreeSet::from(["sync".into()]),
        true,
        PermissionState::Granted,
    )
    .unwrap();
    let mut coords = HostCoordinatorRegistry::default();
    let mut host = NativeBackgroundHost::new(1, 1, HeadlessWakeBudget::default());
    let reg = |id: &str| {
        BTreeMap::from([
            ("taskId".into(), json!(id)),
            ("minIntervalMs".into(), json!(60_000)),
        ])
    };
    let hold = |door: &mut ModuleDoor, coords: &mut HostCoordinatorRegistry| {
        door.admit_call(
            coords,
            PACKAGE_ID,
            "registerSync",
            &reg("holder"),
            10,
            CallOrigin::App,
            false,
            true,
            false,
            None,
            None,
        )
        .unwrap()
        .0
        .request_id
    };
    let queue =
        |host: &mut NativeBackgroundHost, door: &mut ModuleDoor, coords: &mut _, id| match host
            .call_through_door(
                door,
                coords,
                "acct-1",
                "registerSync",
                reg(id),
                11,
                CallOrigin::App,
            )
            .unwrap()
        {
            DoorCallOutcome::Queued { request_id, .. } => request_id,
            other => panic!("expected Queued, got {other:?}"),
        };

    // Woken waiter runs exactly once and settles through the door.
    let holder = hold(&mut door, &mut coords);
    let waiter = queue(&mut host, &mut door, &mut coords, "must-wait");
    assert!(host.active_task_ids().is_empty());
    let woken = door
        .deliver_reply(&mut coords, holder, &Ok(json!(true)))
        .unwrap();
    assert!(host.drain_woken(&mut door, &mut coords, woken).is_empty());
    assert_eq!(host.take_resumed(), vec![(waiter, Ok(json!(true)))]);
    assert_eq!(host.active_task_ids(), vec!["must-wait".to_string()]);
    let completions = door
        .trace()
        .iter()
        .filter(|e| matches!(e, DoorTraceEvent::CallCompleted { request_id, .. } if *request_id == waiter))
        .count();
    assert_eq!(completions, 1);
    assert_eq!(door.pending_call_count(), 0);

    // Cancelled waiter never runs and leaves nothing queued in the door.
    let holder = hold(&mut door, &mut coords);
    let waiter = queue(&mut host, &mut door, &mut coords, "withdrawn");
    assert_eq!(
        host.cancel_queued(&mut door, &mut coords, waiter),
        Some(vec![])
    );
    assert_eq!(host.cancel_queued(&mut door, &mut coords, waiter), None);
    let woken = door
        .deliver_reply(&mut coords, holder, &Ok(json!(true)))
        .unwrap();
    assert!(woken.is_empty());
    assert!(host.drain_woken(&mut door, &mut coords, woken).is_empty());
    assert!(host.take_resumed().is_empty());
    assert!(!host.active_task_ids().contains(&"withdrawn".to_string()));
    assert_eq!(door.pending_call_count(), 0);

    // Destroying through the door withdraws queued calls too.
    let holder = hold(&mut door, &mut coords);
    queue(&mut host, &mut door, &mut coords, "dropped");
    assert!(host.destroy_through_door(&mut door, &mut coords).is_empty());
    let woken = door
        .deliver_reply(&mut coords, holder, &Ok(json!(true)))
        .unwrap();
    assert!(woken.is_empty());
    assert_eq!(door.pending_call_count(), 0);
}

#[test]
fn a_waiter_cancelled_or_destroyed_after_its_lease_is_granted_frees_the_lease() {
    use crate::native::{DoorCallOutcome, HeadlessWakeBudget, NativeBackgroundHost};
    use exact_module_door::lease::Admission;

    let mut grants = SessionGrants::default();
    grants.allow_capability("background.sync");
    let mut door = ModuleDoor::new(1, 1, Target::Ios, vec![schema()], grants, false).unwrap();
    door.bind_package(
        PACKAGE_ID,
        "default",
        Binding::Real,
        BTreeSet::from(["sync".into()]),
        true,
        PermissionState::Granted,
    )
    .unwrap();
    let mut coords = HostCoordinatorRegistry::default();
    let mut host = NativeBackgroundHost::new(1, 1, HeadlessWakeBudget::default());
    let reg = |id: &str| {
        BTreeMap::from([
            ("taskId".into(), json!(id)),
            ("minIntervalMs".into(), json!(60_000)),
        ])
    };
    let admit = |door: &mut ModuleDoor, coords: &mut HostCoordinatorRegistry, id: &str| {
        let (ctx, adm) = door
            .admit_call(
                coords,
                PACKAGE_ID,
                "registerSync",
                &reg(id),
                10,
                CallOrigin::App,
                false,
                true,
                false,
                None,
                None,
            )
            .unwrap();
        (ctx.request_id, adm)
    };
    let queue = |host: &mut NativeBackgroundHost,
                 door: &mut ModuleDoor,
                 coords: &mut HostCoordinatorRegistry,
                 id: &str| {
        match host
            .call_through_door(
                door,
                coords,
                "acct-1",
                "registerSync",
                reg(id),
                11,
                CallOrigin::App,
            )
            .unwrap()
        {
            DoorCallOutcome::Queued { request_id, .. } => request_id,
            other => panic!("expected Queued, got {other:?}"),
        }
    };

    // The holder settles, granting its lease to the waiter, and the waiter is cancelled
    // before the woken list is drained. The successor that release wakes runs once.
    let (holder, _) = admit(&mut door, &mut coords, "holder");
    let waiter = queue(&mut host, &mut door, &mut coords, "cancelled");
    let successor = queue(&mut host, &mut door, &mut coords, "successor");
    let woken = door
        .deliver_reply(&mut coords, holder, &Ok(json!(true)))
        .unwrap();
    assert_eq!(woken.iter().map(|w| w.0).collect::<Vec<_>>(), vec![waiter]);
    assert_eq!(
        host.cancel_queued(&mut door, &mut coords, waiter),
        Some(vec![])
    );
    assert!(host.drain_woken(&mut door, &mut coords, woken).is_empty());
    assert_eq!(host.take_resumed(), vec![(successor, Ok(json!(true)))]);
    assert!(!host.active_task_ids().contains(&"cancelled".to_string()));
    let (third, adm) = admit(&mut door, &mut coords, "third");
    assert!(matches!(adm, Admission::Acquired(_)), "{adm:?}");
    door.deliver_reply(&mut coords, third, &Ok(json!(true)))
        .unwrap();

    // Destroying the host between the holder's settlement and the drain frees it too.
    let (holder, _) = admit(&mut door, &mut coords, "holder-2");
    queue(&mut host, &mut door, &mut coords, "destroyed");
    let woken = door
        .deliver_reply(&mut coords, holder, &Ok(json!(true)))
        .unwrap();
    assert_eq!(woken.len(), 1);
    assert!(host.destroy_through_door(&mut door, &mut coords).is_empty());
    assert!(host.drain_woken(&mut door, &mut coords, woken).is_empty());
    assert!(host.take_resumed().is_empty());
    let (after, adm) = admit(&mut door, &mut coords, "after-destroy");
    assert!(matches!(adm, Admission::Acquired(_)), "{adm:?}");
    door.deliver_reply(&mut coords, after, &Ok(json!(true)))
        .unwrap();

    // A successor queued by another host on the same door: the host that cancels the
    // granted waiter, or is destroyed holding it, returns that wake instead of dropping
    // it, and the other host runs the successor.
    let ids = |woken: &[(u64, exact_module_door::lease::LeaseId)]| {
        woken.iter().map(|w| w.0).collect::<Vec<_>>()
    };
    let mut first = NativeBackgroundHost::new(1, 1, HeadlessWakeBudget::default());
    let mut second = NativeBackgroundHost::new(2, 1, HeadlessWakeBudget::default());
    let (holder, _) = admit(&mut door, &mut coords, "holder-3");
    let waiter = queue(&mut first, &mut door, &mut coords, "cancelled-3");
    let successor = queue(&mut second, &mut door, &mut coords, "successor-3");
    let woken = door
        .deliver_reply(&mut coords, holder, &Ok(json!(true)))
        .unwrap();
    assert_eq!(ids(&woken), vec![waiter]);
    let elsewhere = first.cancel_queued(&mut door, &mut coords, waiter).unwrap();
    assert_eq!(ids(&elsewhere), vec![successor]);
    assert!(first.drain_woken(&mut door, &mut coords, woken).is_empty());
    assert!(first.take_resumed().is_empty());
    assert!(second
        .drain_woken(&mut door, &mut coords, elsewhere)
        .is_empty());
    assert_eq!(second.take_resumed(), vec![(successor, Ok(json!(true)))]);
    assert!(second
        .active_task_ids()
        .contains(&"successor-3".to_string()));
    let (third, adm) = admit(&mut door, &mut coords, "third-3");
    assert!(matches!(adm, Admission::Acquired(_)), "{adm:?}");
    door.deliver_reply(&mut coords, third, &Ok(json!(true)))
        .unwrap();

    let (holder, _) = admit(&mut door, &mut coords, "holder-4");
    queue(&mut first, &mut door, &mut coords, "destroyed-4");
    let successor = queue(&mut second, &mut door, &mut coords, "successor-4");
    let woken = door
        .deliver_reply(&mut coords, holder, &Ok(json!(true)))
        .unwrap();
    let elsewhere = first.destroy_through_door(&mut door, &mut coords);
    assert_eq!(ids(&elsewhere), vec![successor]);
    assert!(first.drain_woken(&mut door, &mut coords, woken).is_empty());
    assert!(second
        .drain_woken(&mut door, &mut coords, elsewhere)
        .is_empty());
    assert_eq!(second.take_resumed(), vec![(successor, Ok(json!(true)))]);
    let (_, adm) = admit(&mut door, &mut coords, "after-destroy-4");
    assert!(matches!(adm, Admission::Acquired(_)), "{adm:?}");
}

#[test]
fn e7_hostless_digests_codegen_conformance_and_declared_only_honesty_for_background_sync() {
    use exact_module_receipts::{
        verify_b1_promotion, HourlyModuleEvidence, QualificationKey, RequiredSliceCell,
        SliceQualificationStatus, SliceReceipt,
    };
    use exact_module_schema::codegen::{generate_kotlin, generate_swift6, generate_typescript_dts};
    use exact_module_schema::digest::{
        sha256_hex as schema_sha256, target_impl_digest, target_schema_digest, TargetImplInputs,
    };
    use exact_module_schema::support::HostSupportTable;

    let s = schema();
    let plist: Vec<(&str, &str)> = s
        .slice("sync")
        .unwrap()
        .contributions
        .iter()
        .filter_map(|c| match c {
            BundleContribution::InfoPlist { key, value } => Some((key.as_str(), value.as_str())),
            _ => None,
        })
        .collect();
    // Single source of truth (LLP 1266.003): iOS Info.plist keys derive strictly from
    // app.json `background_tasks`, not competing static package contributions.
    assert!(
        plist.is_empty(),
        "unexpected static plist contributions: {plist:?}"
    );
    let table = HostSupportTable::generate(&[&s]).unwrap();
    let swift_stub = generate_swift6(&s, "sync", "ExactModules").unwrap();
    let kotlin_stub = generate_kotlin(&s, "sync").unwrap();
    let web_dts = generate_typescript_dts(&s);

    let swift_store_src = include_str!("../swift/ExactBackgroundStore.swift");
    let swift_src = include_str!("../swift/ExactBackground.swift");
    let kotlin_src = include_str!("../android/ExactBackground.kt");
    let kotlin_worker_src = include_str!("../android/ExactBackgroundWorker.kt");
    let web_src = include_str!("../web/background.mjs");
    assert!(swift_stub.content.contains("ExactBackgroundSyncSlice"));
    assert!(swift_src.contains("ExactBackgroundSyncSlice"));
    assert!(kotlin_stub.content.contains("ExactBackgroundSyncSlice"));
    assert!(kotlin_src.contains("ExactBackgroundSyncSlice"));
    assert!(web_src.contains("export function implementation"));

    let cargo_lock = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../Cargo.lock"),
    )
    .unwrap();
    let rust_core = BTreeMap::from([
        ("src/lib.rs".into(), include_bytes!("lib.rs").to_vec()),
        ("src/native.rs".into(), include_bytes!("native.rs").to_vec()),
    ]);

    let make_inputs = |impl_files: BTreeMap<String, Vec<u8>>,
                       gen_path: &str,
                       gen_bytes: &[u8],
                       tuple: &str| TargetImplInputs {
        impl_files,
        rust_core_files: rust_core.clone(),
        generated_bindings: BTreeMap::from([(gen_path.into(), gen_bytes.to_vec())]),
        vendor_lockfiles: BTreeMap::from([("Cargo.lock".into(), cargo_lock.to_vec())]),
        compiler_sdk_tuple: tuple.into(),
    };

    let ios_inputs = make_inputs(
        BTreeMap::from([
            (
                "swift/ExactBackgroundStore.swift".into(),
                swift_store_src.as_bytes().to_vec(),
            ),
            (
                "swift/ExactBackground.swift".into(),
                swift_src.as_bytes().to_vec(),
            ),
        ]),
        &swift_stub.relative_path,
        swift_stub.content.as_bytes(),
        "swift-6-ios17",
    );
    let android_inputs = make_inputs(
        BTreeMap::from([
            (
                "android/ExactBackground.kt".into(),
                kotlin_src.as_bytes().to_vec(),
            ),
            (
                "android/ExactBackgroundWorker.kt".into(),
                kotlin_worker_src.as_bytes().to_vec(),
            ),
        ]),
        &kotlin_stub.relative_path,
        kotlin_stub.content.as_bytes(),
        "kotlin-2-api34",
    );
    let web_inputs = make_inputs(
        BTreeMap::from([("web/background.mjs".into(), web_src.as_bytes().to_vec())]),
        &web_dts.relative_path,
        web_dts.content.as_bytes(),
        "web-esm",
    );

    let ios_impl = target_impl_digest(&ios_inputs);
    let android_impl = target_impl_digest(&android_inputs);
    let web_impl = target_impl_digest(&web_inputs);
    assert_eq!(ios_impl, target_impl_digest(&ios_inputs));
    assert_ne!(ios_impl, android_impl);

    let mut mutated_lock = ios_inputs.clone();
    mutated_lock
        .vendor_lockfiles
        .insert("Cargo.lock".into(), b"mutated".to_vec());
    assert_ne!(ios_impl, target_impl_digest(&mutated_lock));

    let required = vec![
        RequiredSliceCell {
            package_id: PACKAGE_ID.into(),
            provider: "default".into(),
            slice: "sync".into(),
            target: Target::Ios,
            expected_impl_digest: ios_impl.clone(),
        },
        RequiredSliceCell {
            package_id: PACKAGE_ID.into(),
            provider: "default".into(),
            slice: "sync".into(),
            target: Target::Android,
            expected_impl_digest: android_impl,
        },
    ];

    let empty_evidence = HourlyModuleEvidence {
        commit: "hostless-unit".into(),
        record_sha256: schema_sha256(b"hostless-unit"),
        single_signer_verified: true,
        unattended_receipts: vec![],
        verified_attestations: vec![],
    };
    let verdict = verify_b1_promotion(&table, &required, &empty_evidence);
    assert!(!verdict.admit_head_advance);
    assert!(matches!(
        verdict.statuses.get("@exact/background:default:sync:ios"),
        Some(SliceQualificationStatus::DeclaredOnly { .. })
    ));
    assert!(matches!(
        verdict
            .statuses
            .get("@exact/background:default:sync:android"),
        Some(SliceQualificationStatus::DeclaredOnly { .. })
    ));

    // Web cell MUST remain DeclaredRefusal.
    let web_cell = vec![RequiredSliceCell {
        package_id: PACKAGE_ID.into(),
        provider: "default".into(),
        slice: "sync".into(),
        target: Target::Web,
        expected_impl_digest: web_impl,
    }];
    let web_verdict = verify_b1_promotion(&table, &web_cell, &empty_evidence);
    assert!(!web_verdict.admit_head_advance);
    assert!(matches!(
        web_verdict
            .statuses
            .get("@exact/background:default:sync:web"),
        Some(SliceQualificationStatus::DeclaredRefusal { .. })
    ));

    // Hostless receipt with `baked_release_driven_externally: false` MUST be refused.
    let ios_schema = target_schema_digest(&s, "default", "sync", Target::Ios).unwrap();
    let hostless_receipt = SliceReceipt {
        package_id: PACKAGE_ID.into(),
        key: QualificationKey {
            target_schema_digest: ios_schema,
            target_impl_digest: ios_impl,
            provider: "default".into(),
            capability_slice: "sync".into(),
            target: Target::Ios,
            os_version: "hostless".into(),
            suite_version: "1".into(),
            receipt_class: ReceiptClass::Unattended,
        },
        passed: true,
        baked_release_driven_externally: false,
        destroy_verified: true,
        two_session_isolated: true,
        trace_parity_passed: true,
    };
    assert!(!hostless_receipt.satisfies_bar());

    #[cfg(target_os = "macos")]
    typecheck_swift6_against_generated_stub(
        &swift_stub.content,
        &[
            "swift/ExactBackgroundStore.swift",
            "swift/ExactBackground.swift",
        ],
        "background-sync",
    );
}

#[cfg(target_os = "macos")]
fn typecheck_swift6_against_generated_stub(stub_src: &str, adapter_rels: &[&str], tag: &str) {
    use std::path::PathBuf;
    use std::process::Command;

    let sdk_out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("xcrun is required on macOS to typecheck the Swift 6 adapter; install Xcode");
    assert!(
        sdk_out.status.success(),
        "xcrun found no iphonesimulator SDK; install Xcode with the iOS Simulator SDK:\n{}",
        String::from_utf8_lossy(&sdk_out.stderr)
    );
    let sdk = String::from_utf8_lossy(&sdk_out.stdout).trim().to_string();
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let runtime_swift = manifest_dir
        .join("../../apple-runtime/ExactModules.swift")
        .canonicalize()
        .unwrap();
    let adapter_swifts: Vec<PathBuf> = adapter_rels
        .iter()
        .map(|rel| manifest_dir.join(rel).canonicalize().unwrap())
        .collect();

    let tmp = std::env::temp_dir().join(format!("exact-swift6-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let mod_path = tmp.join("ExactModules.swiftmodule");
    let build_rt = Command::new("swiftc")
        .args([
            "-swift-version",
            "6",
            "-warnings-as-errors",
            "-enable-library-evolution",
            "-parse-as-library",
            "-emit-module",
            "-emit-module-path",
            mod_path.to_str().unwrap(),
            "-module-name",
            "ExactModules",
            "-sdk",
            &sdk,
            "-target",
            "arm64-apple-ios17.0-simulator",
            runtime_swift.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        build_rt.status.success(),
        "ExactModules build failed:\n{}",
        String::from_utf8_lossy(&build_rt.stderr)
    );

    let stub_path = tmp.join("GeneratedSlice.swift");
    std::fs::write(&stub_path, stub_src).unwrap();
    let mut check_cmd = Command::new("swiftc");
    check_cmd.args([
        "-typecheck",
        "-swift-version",
        "6",
        "-warnings-as-errors",
        "-parse-as-library",
        "-sdk",
        &sdk,
        "-target",
        "arm64-apple-ios17.0-simulator",
        "-I",
        tmp.to_str().unwrap(),
        stub_path.to_str().unwrap(),
    ]);
    for adapter_swift in &adapter_swifts {
        check_cmd.arg(adapter_swift);
    }
    let check = check_cmd.output().unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(
        check.status.success(),
        "Swift 6 typecheck failed for {adapter_rels:?}:\n{}",
        String::from_utf8_lossy(&check.stderr)
    );
}

#[test]
fn regression_ipv6_redirect_validation_u64_interval_bounds_and_fifo_wake_order() {
    use crate::native::{DoorCallOutcome, HeadlessWakeBudget, NativeBackgroundHost};

    // Bracketed IPv6 origin and non-numeric port handling in validate_redirect_chain.
    let mut grants = SessionGrants::default();
    grants.allow_url_origin("net.fetch", Origin::new("https", "[::1]", 8443));
    grants.allow_url_origin("net.fetch", Origin::new("https", "[::1]", 443));
    assert!(validate_redirect_chain(
        &grants,
        &["https://[::1]:8443/upload", "https://[::1]/done"]
    )
    .is_ok());
    assert!(matches!(
        validate_redirect_chain(&grants, &["https://[::1]:notaport/x"]),
        Err(BackgroundError::InvalidRedirectUrl { .. })
    ));
    assert!(matches!(
        validate_redirect_chain(&grants, &["https://api.example:bad/x"]),
        Err(BackgroundError::InvalidRedirectUrl { .. })
    ));

    // min_interval_ms > i64::MAX must be rejected rather than wrapping negative.
    let overflow_reg = SyncRegistration {
        task_id: "overflow".into(),
        min_interval_ms: (i64::MAX as u64) + 1,
        constraints: TaskConstraints::default(),
    };
    assert!(matches!(
        validate_sync_registration(&overflow_reg),
        Err(BackgroundError::InvalidConstraint(_))
    ));

    // drain_woken must preserve FIFO order when draining multiple woken calls.
    let mut bg_grants = SessionGrants::default();
    bg_grants.allow_capability("background.sync");
    let mut door = ModuleDoor::new(19, 1, Target::Ios, vec![schema()], bg_grants, false).unwrap();
    door.bind_package(
        PACKAGE_ID,
        "default",
        Binding::Real,
        BTreeSet::from(["sync".into()]),
        true,
        PermissionState::Granted,
    )
    .unwrap();
    let mut coords = HostCoordinatorRegistry::default();
    let mut host = NativeBackgroundHost::new(19, 1, HeadlessWakeBudget::default());
    let mk = |id: &str| {
        BTreeMap::from([
            ("taskId".into(), json!(id)),
            ("minIntervalMs".into(), json!(60_000)),
        ])
    };
    let (h, _) = door
        .admit_call(
            &mut coords,
            PACKAGE_ID,
            "registerSync",
            &mk("hold"),
            1,
            CallOrigin::App,
            false,
            true,
            false,
            None,
            None,
        )
        .unwrap();
    let DoorCallOutcome::Queued { request_id: w1, .. } = host
        .call_through_door(
            &mut door,
            &mut coords,
            "a",
            "registerSync",
            mk("first"),
            2,
            CallOrigin::App,
        )
        .unwrap()
    else {
        panic!("expected queued w1");
    };
    let DoorCallOutcome::Queued { request_id: w2, .. } = host
        .call_through_door(
            &mut door,
            &mut coords,
            "a",
            "registerSync",
            mk("second"),
            3,
            CallOrigin::App,
        )
        .unwrap()
    else {
        panic!("expected queued w2");
    };
    let woken = door
        .deliver_reply(&mut coords, h.request_id, &Ok(json!(true)))
        .unwrap();
    let _ = host.drain_woken(&mut door, &mut coords, woken);
    let order: Vec<u64> = host.take_resumed().into_iter().map(|(id, _)| id).collect();
    assert_eq!(order, vec![w1, w2]);
}
