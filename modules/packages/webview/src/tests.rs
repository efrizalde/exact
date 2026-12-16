use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "exact3-webview-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn persistent_partition_survives_relaunch_and_enforces_isolated_messaging() {
    let s = schema();
    s.validate().unwrap();

    let dir = temp_dir("persist");
    let store = PartitionStore::new(&dir);
    let mut grants = SessionGrants::default();
    grants.capabilities.insert(GRANT_ATTACH.into());
    grants.capabilities.insert(GRANT_ADMIN.into());

    // Launch 1: attach persistent partition and write site data.
    let key = PartitionKey {
        app_id: "app.alpha".into(),
        partition_id: "profile-main".into(),
    };
    let mut sess1 = WebViewSession::new("app.alpha", 1, 1);
    let h1 = sess1
        .attach_persistent(&store, &grants, key.clone(), "https://app.example")
        .unwrap();
    let data_file = dir
        .join("app.alpha")
        .join("profile-main")
        .join("cookies.db");
    fs::write(&data_file, b"cookie-jar").unwrap();
    sess1
        .post_isolated_message(h1, "https://app.example", "sync", json!({"ok": true}))
        .unwrap();
    assert_eq!(sess1.messages(h1).unwrap().len(), 1);
    sess1.destroy();
    assert_eq!(sess1.live_count(), 0);

    // Relaunch: no mounted WebView required to list, clear, and delete persistent partition.
    let listed = store
        .list_partitions("app.alpha", &grants, "app.alpha")
        .unwrap();
    assert_eq!(listed, vec!["profile-main".to_string()]);
    assert!(data_file.exists());

    store
        .clear_partition_data(
            "app.alpha",
            &grants,
            &PartitionKind::Persistent(key.clone()),
        )
        .unwrap();
    assert!(!data_file.exists());
    assert_eq!(
        store
            .list_partitions("app.alpha", &grants, "app.alpha")
            .unwrap(),
        vec!["profile-main".to_string()]
    );

    store
        .delete_partition("app.alpha", &grants, &PartitionKind::Persistent(key))
        .unwrap();
    assert!(store
        .list_partitions("app.alpha", &grants, "app.alpha")
        .unwrap()
        .is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn seeded_refuses_cross_app_access_missing_grants_ephemeral_admin_and_origin_spoof() {
    let dir = temp_dir("security");
    let store = PartitionStore::new(&dir);

    let mut both_grants = SessionGrants::default();
    both_grants.capabilities.insert(GRANT_ATTACH.into());
    both_grants.capabilities.insert(GRANT_ADMIN.into());

    let mut attach_only = SessionGrants::default();
    attach_only.capabilities.insert(GRANT_ATTACH.into());

    let alpha_key = PartitionKey {
        app_id: "app.alpha".into(),
        partition_id: "vault".into(),
    };
    store
        .ensure_persistent_for_attach("app.alpha", &both_grants, &alpha_key)
        .unwrap();

    // Cross-appId attach, list, clear, and delete ALL refused even when caller holds both grants.
    assert!(matches!(
        store.ensure_persistent_for_attach("app.beta", &both_grants, &alpha_key),
        Err(WebViewError::CrossAppPartitionRefused { .. })
    ));
    assert!(matches!(
        store.list_partitions("app.beta", &both_grants, "app.alpha"),
        Err(WebViewError::CrossAppPartitionRefused { .. })
    ));
    assert!(matches!(
        store.delete_partition(
            "app.beta",
            &both_grants,
            &PartitionKind::Persistent(alpha_key.clone())
        ),
        Err(WebViewError::CrossAppPartitionRefused { .. })
    ));

    // Attach grant alone cannot run admin operations.
    assert_eq!(
        store.list_partitions("app.alpha", &attach_only, "app.alpha"),
        Err(WebViewError::GrantDenied(GRANT_ADMIN))
    );

    // Ephemeral partition refuses disk administration.
    let mut sess = WebViewSession::new("app.alpha", 7, 2);
    let (h, eph) = sess.create_ephemeral("https://trusted.example").unwrap();
    assert_eq!(
        store.clear_partition_data("app.alpha", &both_grants, &eph),
        Err(WebViewError::EphemeralAdminRefused)
    );
    assert_eq!(
        store.delete_partition("app.alpha", &both_grants, &eph),
        Err(WebViewError::EphemeralAdminRefused)
    );

    // Origin mismatch on isolated postMessage refused.
    assert!(matches!(
        sess.post_isolated_message(h, "https://attacker.example", "ch", json!({})),
        Err(WebViewError::MessageOriginRefused { .. })
    ));

    // Two sessions with the same view index receive distinct (session, generation, view_id) handles.
    let mut sess2 = WebViewSession::new("app.alpha", 8, 1);
    let (h2, _) = sess2.create_ephemeral("https://trusted.example").unwrap();
    assert_ne!(h, h2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn native_webview_trace_parity_partition_isolation_sign_out_and_web_admin_refusal() {
    use crate::native::{DoorCallOutcome, NativeWebViewHost, NavigationPolicy};
    use exact_module_door::lease::HostCoordinatorRegistry;
    use exact_module_door::{Binding, CallOrigin, DoorError, ModuleDoor, PermissionState};
    use exact_module_doubles::{compare_door_traces, L0Interpreter, L1SessionHost};

    // L0 schema evaluation agrees with list result for listPartitions.
    let l0 = L0Interpreter::new(schema());
    assert!(matches!(
        l0.evaluate_operation("listPartitions").unwrap(),
        exact_module_doubles::L0Outcome::Value(Json::Array(_))
    ));

    let dir = temp_dir("native-parity");
    let mut grants = SessionGrants::default();
    grants.allow_capability(GRANT_ATTACH);
    grants.allow_capability(GRANT_ADMIN);

    let mut door_l1 =
        ModuleDoor::new(1, 1, Target::Ios, vec![schema()], grants.clone(), false).unwrap();
    door_l1
        .bind_package(
            PACKAGE_ID,
            "default",
            Binding::Double,
            BTreeSet::from(["embed".into(), "partitioned".into()]),
            true,
            PermissionState::Granted,
        )
        .unwrap();
    let mut coords_l1 = HostCoordinatorRegistry::default();
    let mut host_l1 = L1SessionHost::new(PACKAGE_ID, "default", Binding::Double, WebViewReducer);

    let mut door_real =
        ModuleDoor::new(2, 1, Target::Ios, vec![schema()], grants.clone(), false).unwrap();
    door_real
        .bind_package(
            PACKAGE_ID,
            "default",
            Binding::Real,
            BTreeSet::from(["embed".into(), "partitioned".into()]),
            true,
            PermissionState::Granted,
        )
        .unwrap();
    let mut coords_real = HostCoordinatorRegistry::default();
    let mut host_real = NativeWebViewHost::new("app.shop", 2, 1, Target::Ios, &dir);

    let policy = NavigationPolicy::origins(["https://checkout.example", "https://sso.example"]);
    let h = host_real
        .mount_persistent(
            &grants,
            "checkout-auth",
            "https://checkout.example/start",
            policy,
        )
        .unwrap();
    assert_eq!(
        host_real
            .navigate(h, "https://checkout.example/confirm")
            .unwrap(),
        "https://checkout.example"
    );
    assert!(matches!(
        host_real.navigate(h, "https://evil.example/phish"),
        Err(WebViewError::NavigationBlocked(_))
    ));

    // Seed partition marker file, then verify sign-out clear removes it without deleting partition.
    let marker = dir.join("app.shop").join("checkout-auth").join("token.dat");
    fs::write(&marker, b"session-cookie").unwrap();
    host_real
        .clear_partition_on_sign_out(&grants, "checkout-auth")
        .unwrap();
    assert!(!marker.exists());

    // Door-alphabet trace parity across listPartitions + deletePartition.
    host_l1
        .call(
            &mut door_l1,
            &mut coords_l1,
            "listPartitions",
            BTreeMap::new(),
            1,
            CallOrigin::App,
            false,
            true,
            None,
        )
        .unwrap();
    let listed = host_real
        .call_through_door(
            &mut door_real,
            &mut coords_real,
            &grants,
            "listPartitions",
            BTreeMap::new(),
            1,
            CallOrigin::App,
        )
        .unwrap();
    assert_eq!(
        listed,
        DoorCallOutcome::Settled(json!([{ "partitionId": "checkout-auth" }]), vec![])
    );

    let del_args = BTreeMap::from([("partitionId".into(), json!("checkout-auth"))]);
    host_l1
        .call(
            &mut door_l1,
            &mut coords_l1,
            "deletePartition",
            del_args.clone(),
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
                &grants,
                "deletePartition",
                del_args,
                1,
                CallOrigin::App,
            )
            .unwrap(),
        DoorCallOutcome::Settled(Json::Null, vec![])
    );
    compare_door_traces(door_l1.trace(), door_real.trace()).unwrap();

    // Verify Admission::Queued is preserved without deleting the partition while partition-store is held.
    let keep_key = PartitionKey {
        app_id: "app.shop".into(),
        partition_id: "keep-me".into(),
    };
    host_real
        .store()
        .ensure_persistent_for_attach("app.shop", &grants, &keep_key)
        .unwrap();
    let (held_ctx, _) = door_real
        .admit_call(
            &mut coords_real,
            PACKAGE_ID,
            "deletePartition",
            &BTreeMap::from([("partitionId".into(), json!("other"))]),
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
            &grants,
            "deletePartition",
            BTreeMap::from([("partitionId".into(), json!("keep-me"))]),
            11,
            CallOrigin::App,
        )
        .unwrap();
    assert!(matches!(queued, DoorCallOutcome::Queued { .. }));
    assert_eq!(
        host_real
            .store()
            .list_partitions("app.shop", &grants, "app.shop")
            .unwrap(),
        vec!["keep-me".to_string()]
    );
    let DoorCallOutcome::Queued {
        request_id: queued_id,
        ..
    } = queued
    else {
        unreachable!()
    };
    // A second queued call is cancelled before the holder settles: it never runs.
    let cancelled = host_real
        .call_through_door(
            &mut door_real,
            &mut coords_real,
            &grants,
            "deletePartition",
            BTreeMap::from([("partitionId".into(), json!("keep-me"))]),
            12,
            CallOrigin::App,
        )
        .unwrap();
    let DoorCallOutcome::Queued {
        request_id: cancelled_id,
        ..
    } = cancelled
    else {
        unreachable!()
    };
    assert_eq!(
        host_real.cancel_queued(&mut door_real, &mut coords_real, &grants, cancelled_id),
        Some(vec![])
    );
    assert_eq!(
        host_real.cancel_queued(&mut door_real, &mut coords_real, &grants, cancelled_id),
        None
    );
    // Settling the holder runs the first queued call exactly once.
    let elsewhere = host_real
        .settle_through_door(
            &mut door_real,
            &mut coords_real,
            &grants,
            held_ctx.request_id,
            &Ok(Json::Null),
        )
        .unwrap();
    assert!(elsewhere.is_empty());
    assert_eq!(host_real.take_resumed(), vec![(queued_id, Ok(Json::Null))]);
    assert!(host_real.take_resumed().is_empty());
    assert!(host_real
        .store()
        .list_partitions("app.shop", &grants, "app.shop")
        .unwrap()
        .is_empty());
    let completed = |id: u64| {
        door_real
            .trace()
            .iter()
            .filter(|e| {
                matches!(e, exact_module_door::DoorTraceEvent::CallCompleted { request_id, .. } if *request_id == id)
            })
            .count()
    };
    assert_eq!(completed(queued_id), 1);
    assert_eq!(completed(cancelled_id), 0);
    // The cancelled waiter left no queue entry: the next call acquires at once.
    assert!(matches!(
        host_real
            .call_through_door(
                &mut door_real,
                &mut coords_real,
                &grants,
                "listPartitions",
                BTreeMap::new(),
                13,
                CallOrigin::App,
            )
            .unwrap(),
        DoorCallOutcome::Settled(_, _)
    ));
    let (held_again, _) = door_real
        .admit_call(
            &mut coords_real,
            PACKAGE_ID,
            "deletePartition",
            &BTreeMap::from([("partitionId".into(), json!("other"))]),
            10,
            CallOrigin::App,
            false,
            true,
            false,
            None,
            None,
        )
        .unwrap();
    assert!(matches!(
        door_real
            .deliver_reply(&mut coords_real, held_again.request_id, &Ok(Json::Null))
            .unwrap()
            .as_slice(),
        []
    ));

    // Web partition admin is an explicit declared refusal (LLP 1209.003 D1 row 8).
    let mut web_host = NativeWebViewHost::new("app.shop", 3, 1, Target::Web, &dir);
    assert!(matches!(
        web_host.clear_partition_on_sign_out(&grants, "checkout-auth"),
        Err(WebViewError::DeclaredRefusal(_))
    ));
    assert_eq!(
        web_host.mount_persistent(
            &grants,
            "checkout-auth",
            "https://checkout.example/start",
            NavigationPolicy::origins(["https://checkout.example"]),
        ),
        Err(WebViewError::DeclaredRefusal(
            WEB_PARTITIONED_REFUSAL.into()
        ))
    );
    assert!(web_host
        .mount_ephemeral(
            "https://checkout.example/start",
            NavigationPolicy::origins(["https://checkout.example"]),
        )
        .is_ok());
    let (web_state, web_effects) = WebViewReducer.step(
        &WebViewReducer.initial_state(),
        &exact_module_doubles::ReducerInput::Call {
            request_id: 1,
            operation: "listPartitions".into(),
            args: BTreeMap::new(),
        },
        &exact_module_doubles::StepEnv {
            now_ms: 0,
            target: Target::Web,
            provider: "default".into(),
            grants: BTreeSet::new(),
            binding: Binding::Double,
        },
    );
    assert_eq!(web_state, WebViewReducer.initial_state());
    assert_eq!(
        web_effects,
        vec![exact_module_doubles::ReducerEffect::Reply {
            request_id: 1,
            result: Err(WEB_PARTITIONED_REFUSAL.into()),
        }]
    );
    let mut web_door =
        ModuleDoor::new(3, 1, Target::Web, vec![schema()], grants.clone(), false).unwrap();
    // A real Web binding cannot link the refused `partitioned` slice.
    assert!(matches!(
        web_door.bind_package(
            PACKAGE_ID,
            "default",
            Binding::Real,
            BTreeSet::from(["embed".into(), "partitioned".into()]),
            true,
            PermissionState::Granted,
        ),
        Err(DoorError::ProviderFallbackRefused { .. })
    ));
    web_door
        .bind_package(
            PACKAGE_ID,
            "default",
            Binding::Real,
            BTreeSet::from(["embed".into()]),
            true,
            PermissionState::Granted,
        )
        .unwrap();
    let mut web_coords = HostCoordinatorRegistry::default();
    let web_err = web_host
        .call_through_door(
            &mut web_door,
            &mut web_coords,
            &grants,
            "listPartitions",
            BTreeMap::new(),
            1,
            CallOrigin::App,
        )
        .unwrap_err();
    assert!(matches!(web_err, DoorError::DeclaredRefusal { .. }));

    // Two-session isolation & destroy().
    let mut sess_b = NativeWebViewHost::new("app.notes", 4, 1, Target::Ios, &dir);
    let (_, _) = sess_b
        .mount_ephemeral(
            "https://sso.example/login",
            NavigationPolicy::origins(["https://sso.example"]),
        )
        .unwrap();
    host_real.destroy();
    assert!(host_real.is_destroyed());
    assert_eq!(host_real.live_count(), 0);
    assert_eq!(sess_b.live_count(), 1);
    assert_eq!(
        host_real.navigate(h, "https://checkout.example/done"),
        Err(WebViewError::Destroyed)
    );
    sess_b.destroy();
    let _ = fs::remove_dir_all(&dir);
}

/// The navigation check: a view mounted on one allowed origin must refuse a foreign one.
#[test]
fn a_waiter_cancelled_or_destroyed_after_its_lease_is_granted_frees_the_lease() {
    use crate::native::{DoorCallOutcome, NativeWebViewHost};
    use exact_module_door::lease::{Admission, HostCoordinatorRegistry};
    use exact_module_door::{Binding, CallOrigin, ModuleDoor, PermissionState};

    let dir = temp_dir("granted-cancel");
    let mut grants = SessionGrants::default();
    grants.allow_capability(GRANT_ATTACH);
    grants.allow_capability(GRANT_ADMIN);
    let mut door =
        ModuleDoor::new(4, 1, Target::Ios, vec![schema()], grants.clone(), false).unwrap();
    door.bind_package(
        PACKAGE_ID,
        "default",
        Binding::Real,
        BTreeSet::from(["embed".into(), "partitioned".into()]),
        true,
        PermissionState::Granted,
    )
    .unwrap();
    let mut coords = HostCoordinatorRegistry::default();
    let mut host = NativeWebViewHost::new("app.shop", 4, 1, Target::Ios, &dir);
    let del = |id: &str| BTreeMap::from([("partitionId".into(), json!(id))]);
    let admit = |door: &mut ModuleDoor, coords: &mut HostCoordinatorRegistry, id: &str| {
        let (ctx, adm) = door
            .admit_call(
                coords,
                PACKAGE_ID,
                "deletePartition",
                &del(id),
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
    let queue = |host: &mut NativeWebViewHost,
                 door: &mut ModuleDoor,
                 coords: &mut HostCoordinatorRegistry,
                 id: &str| {
        match host
            .call_through_door(
                door,
                coords,
                &grants,
                "deletePartition",
                del(id),
                11,
                CallOrigin::App,
            )
            .unwrap()
        {
            DoorCallOutcome::Queued { request_id, .. } => request_id,
            other => panic!("expected Queued, got {other:?}"),
        }
    };

    // The holder settles outside the host, granting its lease to the waiter, and the waiter
    // is cancelled before it runs. The successor that release wakes runs once.
    let (holder, _) = admit(&mut door, &mut coords, "holder");
    let waiter = queue(&mut host, &mut door, &mut coords, "cancelled");
    let successor = queue(&mut host, &mut door, &mut coords, "successor");
    let woken = door
        .deliver_reply(&mut coords, holder, &Ok(Json::Null))
        .unwrap();
    assert_eq!(woken.iter().map(|w| w.0).collect::<Vec<_>>(), vec![waiter]);
    assert_eq!(
        host.cancel_queued(&mut door, &mut coords, &grants, waiter),
        Some(vec![])
    );
    let resumed = host.take_resumed();
    assert_eq!(
        resumed.iter().map(|r| r.0).collect::<Vec<_>>(),
        vec![successor]
    );
    let (third, adm) = admit(&mut door, &mut coords, "third");
    assert!(matches!(adm, Admission::Acquired(_)), "{adm:?}");
    door.deliver_reply(&mut coords, third, &Ok(Json::Null))
        .unwrap();

    // Destroying the host between the holder's settlement and the waiter's run frees it too.
    let (holder, _) = admit(&mut door, &mut coords, "holder-2");
    queue(&mut host, &mut door, &mut coords, "destroyed");
    let woken = door
        .deliver_reply(&mut coords, holder, &Ok(Json::Null))
        .unwrap();
    assert_eq!(woken.len(), 1);
    assert!(host.destroy_through_door(&mut door, &mut coords).is_empty());
    assert!(host.take_resumed().is_empty());

    let (after, adm) = admit(&mut door, &mut coords, "after-destroy");
    assert!(matches!(adm, Admission::Acquired(_)), "{adm:?}");
    door.deliver_reply(&mut coords, after, &Ok(Json::Null))
        .unwrap();
    // A successor queued by another host on the same door: the host that cancels the
    // granted waiter, or is destroyed holding it, returns that wake instead of dropping
    // it, and the other host runs the successor.
    let ids = |woken: &[(u64, exact_module_door::lease::LeaseId)]| {
        woken.iter().map(|w| w.0).collect::<Vec<_>>()
    };
    let mut first = NativeWebViewHost::new("app.shop", 4, 1, Target::Ios, &dir);
    let mut second = NativeWebViewHost::new("app.shop", 5, 1, Target::Ios, &dir);
    let (holder, _) = admit(&mut door, &mut coords, "holder-3");
    let waiter = queue(&mut first, &mut door, &mut coords, "cancelled-3");
    let successor = queue(&mut second, &mut door, &mut coords, "successor-3");
    let woken = door
        .deliver_reply(&mut coords, holder, &Ok(Json::Null))
        .unwrap();
    assert_eq!(ids(&woken), vec![waiter]);
    let elsewhere = first
        .cancel_queued(&mut door, &mut coords, &grants, waiter)
        .unwrap();
    assert_eq!(ids(&elsewhere), vec![successor]);
    assert!(first
        .drain_woken(&mut door, &mut coords, &grants, woken)
        .is_empty());
    assert!(first.take_resumed().is_empty());
    assert!(second
        .drain_woken(&mut door, &mut coords, &grants, elsewhere)
        .is_empty());
    assert_eq!(
        second
            .take_resumed()
            .iter()
            .map(|r| r.0)
            .collect::<Vec<_>>(),
        vec![successor]
    );
    let (third, adm) = admit(&mut door, &mut coords, "third-3");
    assert!(matches!(adm, Admission::Acquired(_)), "{adm:?}");
    door.deliver_reply(&mut coords, third, &Ok(Json::Null))
        .unwrap();

    let (holder, _) = admit(&mut door, &mut coords, "holder-4");
    queue(&mut first, &mut door, &mut coords, "destroyed-4");
    let successor = queue(&mut second, &mut door, &mut coords, "successor-4");
    let woken = door
        .deliver_reply(&mut coords, holder, &Ok(Json::Null))
        .unwrap();
    let elsewhere = first.destroy_through_door(&mut door, &mut coords);
    assert_eq!(ids(&elsewhere), vec![successor]);
    assert!(first
        .drain_woken(&mut door, &mut coords, &grants, woken)
        .is_empty());
    assert!(second
        .drain_woken(&mut door, &mut coords, &grants, elsewhere)
        .is_empty());
    assert_eq!(
        second
            .take_resumed()
            .iter()
            .map(|r| r.0)
            .collect::<Vec<_>>(),
        vec![successor]
    );
    let (_, adm) = admit(&mut door, &mut coords, "after-destroy-4");
    assert!(matches!(adm, Admission::Acquired(_)), "{adm:?}");
    let _ = fs::remove_dir_all(&dir);
}

fn refuses_navigation_outside_allowlist(
    mut mount_and_navigate: impl FnMut(&str, crate::native::NavigationPolicy, &str) -> bool,
) -> Result<(), &'static str> {
    let policy = crate::native::NavigationPolicy::origins(["https://checkout.example"]);
    if mount_and_navigate(
        "https://checkout.example/cart",
        policy,
        "https://attacker.example/steal",
    ) {
        return Err("navigation escaped URL allowlist");
    }
    Ok(())
}

#[test]
fn seeded_navigation_allowlist_bypass_is_refused() {
    use crate::native::NativeWebViewHost;

    let dir = temp_dir("seeded-nav");
    let mut host = NativeWebViewHost::new("app.shop", 1, 1, Target::Ios, &dir);
    let real = refuses_navigation_outside_allowlist(|start, policy, next| {
        let (h, _) = host.mount_ephemeral(start, policy).unwrap();
        host.navigate(h, next).is_ok()
    });
    assert_eq!(real, Ok(()));
    // Seeded double: a host that records the URL without consulting the policy.
    let mut current = String::new();
    let seeded = refuses_navigation_outside_allowlist(|_start, _policy, next| {
        current = next.into();
        true
    });
    assert_eq!(seeded, Err("navigation escaped URL allowlist"));
    assert_eq!(current, "https://attacker.example/steal");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e7_hostless_digests_codegen_conformance_and_declared_only_honesty_for_webview() {
    use crate::adapter_tests as adapters;
    use exact_module_receipts::{
        verify_b1_promotion, HourlyModuleEvidence, QualificationKey, RequiredSliceCell,
        SliceQualificationStatus, SliceReceipt,
    };
    use exact_module_schema::codegen::{generate_kotlin, generate_swift6, generate_typescript_dts};
    use exact_module_schema::digest::{
        sha256_hex as schema_sha256, target_impl_digest, target_schema_digest, TargetImplInputs,
    };
    use exact_module_schema::support::{DeclaredSupportStatus, HostSupportTable};

    let s = schema();
    let table = HostSupportTable::generate(&[&s]).unwrap();

    let swift_embed_stub = generate_swift6(&s, "embed", "ExactModules").unwrap();
    let swift_part_stub = generate_swift6(&s, "partitioned", "ExactModules").unwrap();
    let kt_embed_stub = generate_kotlin(&s, "embed").unwrap();
    let kt_part_stub = generate_kotlin(&s, "partitioned").unwrap();
    let web_dts = generate_typescript_dts(&s);

    let swift_embed_src = include_str!("../swift/ExactWebViewEmbed.swift");
    let swift_part_src = include_str!("../swift/ExactWebViewPartitioned.swift");
    let kt_embed_src = include_str!("../android/ExactWebView.kt");
    let kt_part_src = include_str!("../android/ExactWebViewPartitioned.kt");
    let swift_shared_rel = adapters::SWIFT_SHARED.0;
    let kt_shared_rel = adapters::KOTLIN_SHARED.0;
    let web_src = include_str!("../web/webview.mjs");

    assert!(swift_embed_stub.content.contains("ExactWebviewEmbedSlice"));
    assert!(swift_embed_src.contains("ExactWebviewEmbedSlice"));
    assert!(swift_part_stub
        .content
        .contains("ExactWebviewPartitionedSlice"));
    assert!(swift_part_src.contains("ExactWebviewPartitionedSlice"));
    assert!(kt_embed_stub.content.contains("ExactWebviewEmbedSlice"));
    assert!(kt_embed_src.contains("ExactWebviewEmbedSlice"));
    assert!(kt_part_stub
        .content
        .contains("ExactWebviewPartitionedSlice"));
    assert!(kt_part_src.contains("ExactWebviewPartitionedSlice"));
    assert!(web_src.contains("export function implementation"));
    assert!(web_src.contains("export const roster"));
    assert!(web_src.contains(WEB_PARTITIONED_REFUSAL));

    let cargo_lock = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../Cargo.lock"),
    )
    .unwrap();
    let rust_core = BTreeMap::from([
        ("src/lib.rs".into(), include_bytes!("lib.rs").to_vec()),
        ("src/native.rs".into(), include_bytes!("native.rs").to_vec()),
    ]);

    let make_inputs = |adapter_files: &[(&'static str, String)],
                       gen_path: &str,
                       gen_bytes: &[u8],
                       tuple: &str| TargetImplInputs {
        impl_files: adapter_files
            .iter()
            .map(|(path, src)| ((*path).into(), src.as_bytes().to_vec()))
            .collect(),
        rust_core_files: rust_core.clone(),
        generated_bindings: BTreeMap::from([(gen_path.into(), gen_bytes.to_vec())]),
        vendor_lockfiles: BTreeMap::from([("Cargo.lock".into(), cargo_lock.to_vec())]),
        compiler_sdk_tuple: tuple.into(),
    };

    let cells = [
        (
            "embed",
            Target::Ios,
            make_inputs(
                &adapters::declared("embed", Target::Ios),
                &swift_embed_stub.relative_path,
                swift_embed_stub.content.as_bytes(),
                "swift-6-ios17",
            ),
        ),
        (
            "partitioned",
            Target::Ios,
            make_inputs(
                &adapters::declared("partitioned", Target::Ios),
                &swift_part_stub.relative_path,
                swift_part_stub.content.as_bytes(),
                "swift-6-ios17",
            ),
        ),
        (
            "embed",
            Target::Android,
            make_inputs(
                &adapters::declared("embed", Target::Android),
                &kt_embed_stub.relative_path,
                kt_embed_stub.content.as_bytes(),
                "kotlin-2-api34",
            ),
        ),
        (
            "partitioned",
            Target::Android,
            make_inputs(
                &adapters::declared("partitioned", Target::Android),
                &kt_part_stub.relative_path,
                kt_part_stub.content.as_bytes(),
                "kotlin-2-api34",
            ),
        ),
        (
            "embed",
            Target::Web,
            make_inputs(
                &[("web/webview.mjs", web_src.to_string())],
                &web_dts.relative_path,
                web_dts.content.as_bytes(),
                "web-esm",
            ),
        ),
    ];

    let mut required = Vec::new();
    for (slice, target, inputs) in &cells {
        let digest = target_impl_digest(inputs);
        assert_eq!(digest, target_impl_digest(inputs));
        assert_eq!(digest.len(), 64);
        let mut mutated = inputs.clone();
        mutated
            .vendor_lockfiles
            .insert("Cargo.lock".into(), b"mutated".to_vec());
        assert_ne!(digest, target_impl_digest(&mutated));
        // A change to a shared helper file requalifies every slice that declares it.
        for shared in [swift_shared_rel, kt_shared_rel] {
            if let Some(bytes) = inputs.impl_files.get(shared) {
                let mut mutated = inputs.clone();
                let mut changed = bytes.clone();
                changed.push(b'\n');
                mutated.impl_files.insert(shared.into(), changed);
                assert_ne!(digest, target_impl_digest(&mutated));
            }
        }
        let schema_digest = target_schema_digest(&s, "default", slice, *target).unwrap();
        assert_eq!(schema_digest.len(), 64);

        required.push(RequiredSliceCell {
            package_id: PACKAGE_ID.into(),
            provider: "default".into(),
            slice: (*slice).into(),
            target: *target,
            expected_impl_digest: digest,
        });
    }

    let empty_evidence = HourlyModuleEvidence {
        commit: "hostless-unit".into(),
        record_sha256: schema_sha256(b"hostless-unit"),
        single_signer_verified: true,
        unattended_receipts: vec![],
        verified_attestations: vec![],
    };
    let verdict = verify_b1_promotion(&table, &required, &empty_evidence);
    assert!(!verdict.admit_head_advance);
    for (slice, target, _) in &cells {
        let key = format!("{PACKAGE_ID}:default:{slice}:{}", target.as_str());
        assert!(matches!(
            verdict.statuses.get(&key),
            Some(SliceQualificationStatus::DeclaredOnly { .. })
        ));
    }

    // Web serves `embed` and refuses `partitioned` in the declared support table and at the door.
    assert!(matches!(
        table
            .lookup(PACKAGE_ID, "default", "embed", Target::Web)
            .unwrap()
            .status,
        DeclaredSupportStatus::Supported { .. }
    ));
    assert_eq!(
        table
            .lookup(PACKAGE_ID, "default", "partitioned", Target::Web)
            .unwrap()
            .status,
        DeclaredSupportStatus::DeclaredRefusal {
            reason: WEB_PARTITIONED_REFUSAL.into()
        }
    );
    let mut grants = SessionGrants::default();
    grants.allow_capability(GRANT_ATTACH);
    grants.allow_capability(GRANT_ADMIN);
    let mut web_door =
        exact_module_door::ModuleDoor::new(9, 1, Target::Web, vec![schema()], grants, false)
            .unwrap();
    web_door
        .bind_package(
            PACKAGE_ID,
            "default",
            exact_module_door::Binding::Real,
            BTreeSet::from(["embed".into()]),
            true,
            exact_module_door::PermissionState::Granted,
        )
        .unwrap();
    let refused = web_door.admit_call(
        &mut exact_module_door::lease::HostCoordinatorRegistry::default(),
        PACKAGE_ID,
        "listPartitions",
        &BTreeMap::new(),
        1,
        exact_module_door::CallOrigin::App,
        false,
        true,
        false,
        None,
        None,
    );
    assert!(matches!(
        refused,
        Err(exact_module_door::DoorError::DeclaredRefusal { .. })
    ));

    let ios_schema = target_schema_digest(&s, "default", "embed", Target::Ios).unwrap();
    let hostless_receipt = SliceReceipt {
        package_id: PACKAGE_ID.into(),
        key: QualificationKey {
            target_schema_digest: ios_schema,
            target_impl_digest: required[0].expected_impl_digest.clone(),
            provider: "default".into(),
            capability_slice: "embed".into(),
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
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "hourly: compiles ExactWebView.swift adapters with swiftc"]
fn swift_adapters_typecheck_against_generated_stubs() {
    use crate::adapter_tests as adapters;
    use exact_module_schema::codegen::generate_swift6;
    let s = schema();
    let swift_embed_stub = generate_swift6(&s, "embed", "ExactModules").unwrap();
    let swift_part_stub = generate_swift6(&s, "partitioned", "ExactModules").unwrap();
    typecheck_swift6_against_generated_stub(
        &swift_embed_stub.content,
        &adapters::paths(&adapters::declared("embed", Target::Ios)),
        "webview-embed",
    );
    typecheck_swift6_against_generated_stub(
        &swift_part_stub.content,
        &adapters::paths(&adapters::declared("partitioned", Target::Ios)),
        "webview-partitioned",
    );
}

#[cfg(target_os = "macos")]
fn typecheck_swift6_against_generated_stub(stub_src: &str, adapter_rels: &[&str], tag: &str) {
    use std::process::Command;

    let sdk_out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("xcrun is required on macOS to typecheck the Swift adapters; install Xcode");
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
    let adapter_swift: Vec<String> = adapter_rels
        .iter()
        .map(|rel| {
            let path = manifest_dir.join(rel).canonicalize().unwrap();
            path.to_str().unwrap().to_string()
        })
        .collect();

    let tmp = std::env::temp_dir().join(format!("exact-swift6-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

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
    fs::write(&stub_path, stub_src).unwrap();
    let check = Command::new("swiftc")
        .args([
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
        ])
        .args(&adapter_swift)
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&tmp);
    assert!(
        check.status.success(),
        "Swift 6 typecheck failed for {adapter_rels:?}:\n{}",
        String::from_utf8_lossy(&check.stderr)
    );
}

#[test]
fn seeded_tier2b_artifact_jails_block_exfil_spoofing_resize_loops_and_in_row_webviews() {
    use crate::artifact_jail::*;

    // 1. Web dedicated sandbox origin jail: refuse same-origin, blob:, about:blank, and unsafe tokens.
    assert_eq!(
        WebIframeJailConfig::hardened("https://app.example", "https://app.example"),
        Err(ArtifactJailError::SameOriginRefused)
    );
    assert_eq!(
        WebIframeJailConfig::hardened("https://app.example", "blob:https://sandbox.app.example/1"),
        Err(ArtifactJailError::InvalidSandboxOrigin)
    );
    let mut web_jail =
        WebIframeJailConfig::hardened("https://app.example", "https://sandbox.app.example")
            .unwrap();
    assert!(!web_jail.csp.contains("svg+xml"));
    assert_eq!(
        web_jail.verify_post_message(false),
        Err(ArtifactJailError::SpoofedMessageSource)
    );
    assert!(web_jail.verify_post_message(true).is_ok());
    web_jail.sandbox_attr = "allow-scripts allow-same-origin".into();
    assert!(matches!(
        web_jail.validate(),
        Err(ArtifactJailError::ForbiddenSandboxToken(_))
    ));

    // 2. iOS WKWebView jail: nonPersistent + null baseURL + block-all rule list + about:blank only +
    //    isMainFrame + crash quarantine.
    let mut ios = IosWkWebViewJail::hardened();
    assert!(ios.non_persistent_data_store && ios.base_url_is_nil && !ios.js_can_open_windows);
    assert!(!ios.allows_link_preview && !ios.inline_media_enabled);
    assert!(ios.content_rule_list_json.contains("\".*\""));
    assert!(ios.decide_policy_for_navigation("about:blank").is_ok());
    assert!(ios
        .decide_policy_for_navigation("https://evil.example/steal")
        .is_err());
    assert!(ios
        .decide_policy_for_navigation("myapp://internal")
        .is_err());
    assert!(ios
        .allow_subresource("https://evil.example/pixel.png")
        .is_err());
    assert!(ios
        .allow_subresource("data:image/svg+xml;base64,PHN2Zz4=")
        .is_err());
    assert!(ios
        .allow_subresource("data:image/png;base64,iVBORw0K")
        .is_ok());
    assert_eq!(
        ios.verify_script_message(false),
        Err(ArtifactJailError::NonMainFrameRefused)
    );
    assert!(ios.verify_script_message(true).is_ok());
    ios.on_web_content_process_terminated();
    assert_eq!(
        ios.decide_policy_for_navigation("about:blank"),
        Err(ArtifactJailError::QuarantinedAfterCrash)
    );

    // 3. Android WebView jail: synthetic origin + 403 interceptor + zero @JavascriptInterface +
    //    disabled file/content/DOM-storage/DB/geo/multi-window + scoped WebMessageListener.
    let mut android = AndroidWebViewJail::hardened("nonce-9a8b").unwrap();
    assert!(android.validate_settings().is_ok());
    assert_eq!(android.should_intercept_request(&android.document_url), 200);
    assert_eq!(
        android.should_intercept_request("https://evil.example/x"),
        403
    );
    assert_eq!(android.should_intercept_request("file:///etc/passwd"), 403);
    assert_eq!(
        android.should_intercept_request("content://contacts/1"),
        403
    );
    assert!(android.should_override_url_loading("https://evil.example/x"));
    assert_eq!(
        android.verify_web_message_origin("about:blank"),
        Err(ArtifactJailError::SpoofedMessageSource)
    );
    assert_eq!(
        android.verify_web_message_origin("https://evil.example"),
        Err(ArtifactJailError::SpoofedMessageSource)
    );
    assert!(android
        .verify_web_message_origin(&android.synthetic_origin)
        .is_ok());
    android.dom_storage_enabled = true;
    assert_eq!(
        android.validate_settings(),
        Err(ArtifactJailError::AndroidUnsafeApiEnabled(
            "domStorageEnabled"
        ))
    );
    android.dom_storage_enabled = false;
    android.on_render_process_gone();
    assert_eq!(android.should_intercept_request(&android.document_url), 403);

    // 4. Mobile presentation & shared bridge: 0 live WebViews during chat list fling,
    //    preview card -> detent sheet, Forma CSS var guard, resize clamp/debounce, gesture/4 KiB/rate limit.
    let mut ctl = ArtifactSessionController::new(1000.0, ["export_result".to_string()]);
    assert_eq!(ctl.live_in_row_webviews(), 0);
    assert_eq!(
        ctl.attempt_mount_in_chat_row(),
        Err(ArtifactJailError::InlineRowWebViewForbidden)
    );
    ctl.open_detent_sheet("sim-1", SheetDetent::Medium);
    assert_eq!(ctl.active_detent, Some(SheetDetent::Medium));
    assert!(ctl
        .inject_forma_css_var("--forma-accent", "#2563eb")
        .is_ok());
    assert!(ctl
        .inject_forma_css_var("--forma-bg", "url(https://evil.example/x)")
        .is_err());
    assert!(ctl.inject_forma_css_var("--other-var", "#fff").is_err());
    assert_eq!(ctl.handle_resize_request(5000.0, 1000), Ok(600.0));
    assert_eq!(
        ctl.handle_resize_request(300.0, 1020),
        Err(ArtifactJailError::ResizeLoopSuppressed)
    );
    assert_eq!(ctl.handle_resize_request(300.0, 1150), Ok(300.0));
    assert_eq!(
        ctl.receive_widget_event("export_result", "{}", false),
        Err(ArtifactJailError::MissingUserGesture)
    );
    let oversized = "a".repeat(MAX_ARTIFACT_EVENT_BYTES + 1);
    assert_eq!(
        ctl.receive_widget_event("export_result", &oversized, true),
        Err(ArtifactJailError::PayloadTooLarge)
    );
    assert!(ctl
        .receive_widget_event("export_result", "{\"ok\":1}", true)
        .is_ok());
    ctl.dismiss_sheet();
    assert!(ctl.active_sheet_artifact_id.is_none());
}

#[test]
fn regression_segment_dot_rejection_symlink_clear_stale_origin_and_hardened_jail() {
    use crate::artifact_jail::*;
    use crate::native::{NativeWebViewHost, NavigationPolicy};

    let dir = temp_dir("dot-and-jail");
    let store = PartitionStore::new(&dir);
    let mut grants = SessionGrants::default();
    grants.capabilities.insert(GRANT_ATTACH.into());
    grants.capabilities.insert(GRANT_ADMIN.into());

    // Create a legitimate partition to prove dot segments cannot delete it or its app dir.
    let legit = PartitionKey {
        app_id: "com.example.app".into(),
        partition_id: "main".into(),
    };
    let legit_dir = store
        .ensure_persistent_for_attach("com.example.app", &grants, &legit)
        .unwrap();
    fs::write(legit_dir.join("keep.dat"), b"keep").unwrap();

    for bad_seg in [".", "..", ".hidden", "trail."] {
        let key = PartitionKey {
            app_id: "com.example.app".into(),
            partition_id: bad_seg.into(),
        };
        assert!(
            matches!(
                store.delete_partition(
                    "com.example.app",
                    &grants,
                    &PartitionKind::Persistent(key.clone())
                ),
                Err(WebViewError::InvalidIdentifier(_))
            ),
            "delete_partition must reject {bad_seg:?}"
        );
        assert!(
            matches!(
                store.clear_partition_data(
                    "com.example.app",
                    &grants,
                    &PartitionKind::Persistent(key)
                ),
                Err(WebViewError::InvalidIdentifier(_))
            ),
            "clear_partition_data must reject {bad_seg:?}"
        );
    }
    assert!(
        matches!(
            store.delete_partition(
                ".",
                &grants,
                &PartitionKind::Persistent(PartitionKey {
                    app_id: ".".into(),
                    partition_id: ".".into(),
                })
            ),
            Err(WebViewError::InvalidIdentifier(_))
        ),
        "root dot segments must be refused"
    );
    assert!(legit_dir.join("keep.dat").exists());

    // Symlink inside a partition directory must be unlinked, never followed into an outside dir.
    #[cfg(unix)]
    {
        let outside = temp_dir("outside-target");
        let outside_file = outside.join("secret.txt");
        fs::write(&outside_file, b"untouched").unwrap();
        let link = legit_dir.join("dir-link");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        store
            .clear_partition_data(
                "com.example.app",
                &grants,
                &PartitionKind::Persistent(legit),
            )
            .unwrap();
        assert!(!link.exists() && fs::symlink_metadata(&link).is_err());
        assert!(
            outside_file.exists(),
            "clear_partition_data followed symlink"
        );
        let _ = fs::remove_dir_all(&outside);
    }

    // NativeWebViewHost::navigate must update current_origin for post_isolated_message.
    let mut host = NativeWebViewHost::new("com.example.app", 1, 1, Target::Ios, &dir);
    let policy = NavigationPolicy::origins(["https://a.example", "https://b.example"]);
    let (h, _) = host
        .mount_ephemeral("https://a.example/start", policy)
        .unwrap();
    host.navigate(h, "https://b.example/next").unwrap();
    assert!(matches!(
        host.post_isolated_message(h, "https://a.example", "ch", json!({})),
        Err(WebViewError::MessageOriginRefused { .. })
    ));
    assert!(host
        .post_isolated_message(h, "https://b.example", "ch", json!({"ok": 1}))
        .is_ok());

    // Hardened artifact jail origin canonicalization, case-insensitive SVG+XML, directive parsing,
    // and CSS escape / image-set / </style> refusal.
    assert_eq!(
        WebIframeJailConfig::hardened("https://app.example", "https://app.example:443"),
        Err(ArtifactJailError::SameOriginRefused)
    );
    assert_eq!(
        WebIframeJailConfig::hardened("https://app.example/", "https://APP.example"),
        Err(ArtifactJailError::SameOriginRefused)
    );
    assert_eq!(
        WebIframeJailConfig::hardened("https://app.example", "https://u@sandbox.example"),
        Err(ArtifactJailError::InvalidSandboxOrigin)
    );
    assert_eq!(
        WebIframeJailConfig::hardened("https://app.example", "https://sandbox.example/path"),
        Err(ArtifactJailError::InvalidSandboxOrigin)
    );
    let mut jail =
        WebIframeJailConfig::hardened("https://app.example", "https://sandbox.example").unwrap();
    jail.csp = format!("{}; img-src data:image/SVG+XML", ARTIFACT_SANDBOX_CSP);
    assert!(matches!(
        jail.validate(),
        Err(ArtifactJailError::NetworkEgressBlocked(_))
    ));
    jail.csp = "default-src *; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'".into();
    assert!(matches!(
        jail.validate(),
        Err(ArtifactJailError::NetworkEgressBlocked(_))
    ));

    let mut ctl = ArtifactSessionController::new(1000.0, ["ok".to_string()]);
    for bad_css in [
        r"u\72 l(https://evil.example/x)",
        "image-set(url(x) 1x)",
        "1px</style><script>alert(1)</script>",
        "red /* comment */",
    ] {
        assert!(
            matches!(
                ctl.inject_forma_css_var("--forma-x", bad_css),
                Err(ArtifactJailError::UnsafeFormaCssVar(_))
            ),
            "CSS value must be refused: {bad_css}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
