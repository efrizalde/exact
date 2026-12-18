use super::host_runner::*;
use super::{pair, parse_strict_line, verify_prefix, WriterReceipts};
use std::{
    collections::BTreeSet,
    env::VarError,
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

pub(super) fn run_all() {
    recovery_predicate_rejects_lost_strict_batch_and_torn_pair();
    writer_requires_complete_ordered_strict_acknowledgements();
    sigkill_receipt_requires_matching_udid_pass_zero_ignored_and_expected_cuts();
    cuts_receipt_requires_all_four_tests_and_omitted_flush_refusal();
    pin_inventory_and_booted_device_lookup_reject_mismatch();
    cargo_requires_both_test_binaries_from_one_complete_build();
    cargo_json_error_formatter_extracts_rendered_compiler_messages();
    bounded_command_respects_deadline_with_inherited_fds();
    toolchain_and_borrowed_env_classification_is_strict();
    target_std_libdir_and_sim_tmp_dir_fail_closed();
    unverified_and_fallback_device_cleanup_verifies_deletion();
}

#[test]
fn recovery_predicate_rejects_lost_strict_batch_and_torn_pair() {
    let rows = pair(1);
    assert_eq!(verify_prefix(&rows, 1), Ok(1));
    assert_eq!(
        verify_prefix(&rows, 2),
        Err("an acknowledged strict batch is missing")
    );
    assert_eq!(
        verify_prefix(&vec![rows[0].clone()], 1),
        Err("a batch recovered only one row")
    );
    let wrong_order = pair(2);
    assert_eq!(
        verify_prefix(&wrong_order, 1),
        Err("recovery does not contain a whole ordered prefix")
    );
}

#[test]
fn writer_requires_complete_ordered_strict_acknowledgements() {
    assert_eq!(parse_strict_line("STRICT 1\n"), Some(1));
    assert_eq!(parse_strict_line("STRICT 13\r\n"), Some(13));
    assert_eq!(parse_strict_line("STRICT +1\n"), None);
    assert_eq!(parse_strict_line("STRICT 1\r\r\n"), None);
    assert_eq!(parse_strict_line("STRICT 1"), None);
    assert_eq!(parse_strict_line("STRICT "), None);
    assert_eq!(
        parse_strict_line("test ios_sim_device::child ... STRICT 1\n"),
        None
    );
    assert_eq!(parse_strict_line("MAINTENANCE\n"), None);

    let mut receipts = WriterReceipts::default();
    receipts.observe("running 1 test\n").unwrap();
    assert!(receipts.observe("STRICT 5\n").is_err());
    receipts.observe("STRICT 1\n").unwrap();
    receipts.observe("MAINTENANCE\n").unwrap();
    assert!(receipts.maintenance);
    for bad in ["STRICT +5\n", "STRICT 1\n", "STRICT 9\n", "STRICT bad\n"] {
        assert!(receipts.observe(bad).is_err(), "{bad:?}");
    }
    receipts.observe("STRICT 5\r\n").unwrap();
    receipts.observe("STRICT 9").unwrap();
    assert_eq!(receipts.strict, 5);
    assert_eq!(receipts.strict_acks(), 2);
}

#[test]
fn sigkill_receipt_requires_matching_udid_pass_zero_ignored_and_expected_cuts() {
    let udid = "abcdef01-2345-4678-9abc-def012345678";
    let test = "test ios_sim_device::ios_sim_native_store_sigkill_durability ...";
    let receipt = format!("sigkill_verified udid={udid} cuts=20 strict_acks=30");
    let summary = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; finished in 1.20s";
    let good = format!("running 1 test\n{test} {receipt}\nok\n\n{summary}\n");
    let good_leading_blank = good.replace(" ... ", " ... \n");
    let expected = SigkillReceipt {
        udid: udid.to_owned(),
        cuts: 20,
        strict_acks: 30,
    };
    assert_eq!(
        parse_sigkill_receipt(true, &good, "", udid),
        Some(expected.clone())
    );
    assert_eq!(
        parse_sigkill_receipt(true, &good_leading_blank, "", udid),
        Some(expected.clone())
    );
    assert_eq!(
        parse_sigkill_receipt(true, &good, "", &udid.to_ascii_uppercase()),
        Some(expected)
    );
    assert_eq!(parse_sigkill_receipt(false, &good, "", udid), None);
    assert_eq!(
        parse_sigkill_receipt(true, &good, "", "22222222-2222-3333-4444-555555555555"),
        None
    );
    assert_eq!(parse_sigkill_receipt(true, &good, "", ""), None);
    assert_eq!(parse_sigkill_receipt(true, &good, "", "other-udid"), None);

    // Forged stderr transcripts, contradictory stderr summaries (including those containing " ... "),
    // and extra test rows on stderr must be rejected.
    let zero_stdout = "running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored;\n";
    assert_eq!(parse_sigkill_receipt(true, zero_stdout, &good, udid), None);
    for bad_stderr in [
        "test result: FAILED. 0 passed; 1 failed; 0 ignored;\n".to_owned(),
        "test result: FAILED. 0 passed; 1 failed; 0 ignored; ... diagnostic\n".to_owned(),
        "test another ... FAILED\n".to_owned(),
        "test another - should panic ... FAILED\n".to_owned(),
        "FAILED\n".to_owned(),
        "ignored\n".to_owned(),
        "ignored, skipped\n".to_owned(),
        "running 1 test\n".to_owned(),
        "test foo\n".to_owned(),
        "failures:\n".to_owned(),
        format!("test other::case ... sigkill_verified udid={udid} cuts=1 strict_acks=1\n"),
    ] {
        assert_eq!(
            parse_sigkill_receipt(true, &good, &bad_stderr, udid),
            None,
            "{bad_stderr}"
        );
    }

    for bad in [
        good.replace("strict_acks=30", "strict_acks=29"),
        good.replace("strict_acks=30", "strict_acks=19"),
        good.replace("cuts=20", "cuts=10"),
        good.replace("cuts=20", "cuts=10 cuts=20"),
        good.replace("cuts=20", "cuts=+20"),
        good.replace("strict_acks=30", "strict_acks=+30"),
        good.replace("sigkill_verified ", "sigkill_verified udid=bad "),
        good.replace(&format!("udid={udid} "), ""),
        good.replace(&receipt, &format!("{receipt} extra=1")),
        good.replace(&receipt, &format!("sigkill_verified udid=bad cuts=1 strict_acks=1\n{receipt}")),
        good.replace("running 1 test", "running 1 tests"),
        good.replace("running 1 test", "running +1 test"),
        good.replace("running 1 test", "running 2 tests"),
        good.replace(" ... ", " ... test another ... FAILED\n"),
        good.replace(" ... ", " ... running 1 test\n"),
        good.replace(" ... ", " ... running 1 tests\n"),
        good.replace(" ... ", " ... ignored\n"),
        good.replace("\nok\n", "\nFAILED\nok\n"),
        good.replace("\nok\n", "\nFAILED <0.02s>\nok\n"),
        good.replace("\nok\n", "\nFAILED: child panicked\nok\n"),
        good.replace("\nok\n", "\nignored\nok\n"),
        good.replace(
            "0 failed; 0 ignored; 0 measured;",
            "0 failed; 0 ignored; 1 failed; 2 ignored; 0 measured;",
        ),
        good.replace("0 ignored; 0 measured; 1 filtered out; finished in 1.20s", "0 ignored;"),
        good.replace("1 filtered out; finished in 1.20s", "1 filtered out;"),
        format!("{summary}\nrunning 1 test\n{test} {receipt}\nok\n"),
        format!("{good}\ntest another ... FAILED\n"),
        format!("{good}\ntest another ... ok\n"),
        format!("{good}\nsigkill_verified udid={udid} cuts=1 strict_acks=1\n"),
        format!("sigkill_verified udid={udid} cuts=1 strict_acks=1\n{good}"),
        format!("{good}\ntest other::case ... sigkill_verified udid={udid} cuts=1 strict_acks=1\n"),
        format!("{good}\ntest result: FAILED. 0 passed; 1 failed; 0 ignored;\n"),
        format!("{good}\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; ... diagnostic\n"),
        format!("running 1 test\n{test} ignored\ntest result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.10s\n"),
        String::new(),
    ] {
        assert_eq!(parse_sigkill_receipt(true, &bad, "", udid), None, "{bad}");
    }
}

#[test]
fn cuts_receipt_requires_all_four_tests_and_omitted_flush_refusal() {
    let good = "\
running 4 tests
test native::cuts_tests::cut_preserves_promised_prefix ... 112 cuts of a second group retained the first strict reply
root before durable files: published root names unavailable bytes
retired file before root sync: published root names unavailable bytes
host never syncs a directory: published root names unavailable bytes
reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts
ok
test native::cuts_tests::seeded_root_slot_before_its_appended_file_is_synced_is_refused ... HostFailure(\"invalid data\")
ok
test native::cuts_tests::the_reader_keeps_the_recovered_rows_through_a_second_cut ... ok
test native::names_tests::native_barrier_uses_apple_fullfsync_boundary ... apple fullfsync boundary verified: dev_null barrier refused with ENODEV
ok

test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 387 filtered out; finished in 2.10s
";
    let expected =
        "reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts";
    assert_eq!(parse_cuts_receipt(true, good, ""), Some(expected));
    let good_leading_blank = good.replace(
        "cut_preserves_promised_prefix ... 112 cuts",
        "cut_preserves_promised_prefix ... \n112 cuts",
    );
    assert_eq!(
        parse_cuts_receipt(true, &good_leading_blank, ""),
        Some(expected)
    );
    assert_eq!(parse_cuts_receipt(false, good, ""), None);

    let zero_stdout = "running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored;\n";
    assert_eq!(parse_cuts_receipt(true, zero_stdout, good), None);
    for bad_stderr in [
        "test result: FAILED. 0 passed; 1 failed; 0 ignored;\n",
        "test result: FAILED. 0 passed; 1 failed; 0 ignored; ... diagnostic\n",
        "test another ... FAILED\n",
        "test another - should panic ... FAILED\n",
        "FAILED\n",
        "ignored\n",
        "ignored, skipped\n",
        "running 1 test\n",
        "test foo\n",
        "failures:\n",
        "test native::cuts_tests::the_reader_keeps_the_recovered_rows_through_a_second_cut ... reply before barrier: forged\n",
    ] {
        assert_eq!(parse_cuts_receipt(true, good, bad_stderr), None, "{bad_stderr}");
    }

    for bad in [
        format!("{good}\ntest another ... FAILED\n"),
        format!("{good}\ntest another ... ok\n"),
        good.replace(
            "cut_preserves_promised_prefix ... 112 cuts",
            "cut_preserves_promised_prefix ... test another ... FAILED\n112 cuts",
        ),
        good.replace("running 4 tests", "running 4 test"),
        good.replace("running 4 tests", "running +4 tests"),
        good.replace("460 commit cuts", "+460 commit cuts"),
        good.replace("838 restarted recovery cuts", "+838 restarted recovery cuts"),
        good.replace(
            "cut_preserves_promised_prefix ... 112 cuts",
            "cut_preserves_promised_prefix ... running 1 tests\n112 cuts",
        ),
        good.replace(
            "0 failed; 0 ignored; 0 measured;",
            "0 failed; 0 ignored; 1 failed; 2 ignored; 0 measured;",
        ),
        format!("{good}\nreply before barrier: reply preceded its log barrier; 0 commit cuts, 0 restarted recovery cuts\n"),
        format!("{good}\nhost never syncs a directory: something else\n"),
        format!("{good}\nHostFailure(\"invalid data\")\n"),
        good.replace(
            "the_reader_keeps_the_recovered_rows_through_a_second_cut ... ok",
            "the_reader_keeps_the_recovered_rows_through_a_second_cut ... reply before barrier: forged\nok",
        ),
        good.replace(
            "HostFailure(\"invalid data\")",
            "no invalid data, unexpected success",
        ),
        good.replace(
            "HostFailure(\"invalid data\")",
            "HostFailure(\"invalid data\")\nHostFailure(\"invalid data\")",
        ),
        good.replace("reply preceded its log barrier", "other"),
        good.replace("460 commit cuts", "0 commit cuts"),
        good.replace("838 restarted recovery cuts", "0 restarted recovery cuts"),
        good.replace(
            "reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts\nok",
            "reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts\nFAILED\nok",
        ),
        good.replace(
            "reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts\nok",
            "reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts\nFAILED <0.02s>\nok",
        ),
        good.replace(
            "reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts\nok",
            "reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts\nFAILED: child panicked\nok",
        ),
        good.replace(
            "apple fullfsync boundary verified: dev_null barrier refused with ENODEV",
            "unrelated",
        ),
        good.replace(
            "reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts\nok",
            "reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts\nignored\nok",
        ),
        good.replace(
            "reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts",
            "reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts\nreply before barrier: reply preceded its log barrier; 1 commit cuts, 1 restarted recovery cuts",
        ),
        good.replace(
            "host never syncs a directory: published root names unavailable bytes",
            "unrelated",
        ),
        good.replace("invalid data", "other"),
        good.replace(
            "4 passed; 0 failed; 0 ignored;",
            "3 passed; 0 failed; 1 ignored;",
        ),
        format!("{good}\ntest result: FAILED. 0 passed; 1 failed; 0 ignored;\n"),
        format!("{good}\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; ... diagnostic\n"),
    ] {
        assert_eq!(parse_cuts_receipt(true, &bad, ""), None, "{bad}");
    }
}

#[test]
fn pin_inventory_and_booted_device_lookup_reject_mismatch() {
    let pin = SimulatorPin {
        runtime: "com.apple.CoreSimulator.SimRuntime.iOS-26-5".to_owned(),
        device_type: "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro".to_owned(),
    };
    let inv = r#"{
        "devicetypes": [{"identifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro", "name": "iPhone 17 Pro"}],
        "runtimes": [{
            "identifier": "com.apple.CoreSimulator.SimRuntime.iOS-26-5",
            "version": "26.5",
            "isAvailable": true,
            "supportedDeviceTypes": [{"identifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro"}]
        }]
    }"#;
    assert_eq!(
        validate_pin_inventory(&pin, inv).unwrap(),
        ValidatedPin {
            runtime_version: "26.5".to_owned(),
            device_name: "iPhone 17 Pro".to_owned(),
        }
    );
    assert_eq!(
        validate_pin_inventory(&pin, &inv.replace("\"26.5\"", "\"26.5.1\"")).unwrap(),
        ValidatedPin {
            runtime_version: "26.5.1".to_owned(),
            device_name: "iPhone 17 Pro".to_owned(),
        }
    );
    assert!(matches!(
        validate_pin_inventory(&pin, &inv.replace("true", "false")),
        Err(EnvError::Unavailable(_))
    ));
    assert!(matches!(
        validate_pin_inventory(&pin, r#"{"runtimes":[],"devicetypes":[null]}"#),
        Err(EnvError::Failed(_))
    ));
    for bad_version in [
        "\"wrong\"",
        "\"26.4\"",
        "\"26.50\"",
        "\"26.5.\"",
        "\"26.5.beta\"",
    ] {
        assert!(
            matches!(
                validate_pin_inventory(&pin, &inv.replace("\"26.5\"", bad_version)),
                Err(EnvError::Failed(_))
            ),
            "{bad_version}"
        );
    }
    let mut builds: serde_json::Value = serde_json::from_str(inv).unwrap();
    let mut runtime = builds["runtimes"][0].clone();
    builds["runtimes"][0]["buildversion"] = "23F73".into();
    runtime["buildversion"] = "23F77".into();
    builds["runtimes"].as_array_mut().unwrap().push(runtime);
    assert_eq!(
        validate_pin_inventory(&pin, &builds.to_string()).unwrap(),
        validate_pin_inventory(&pin, inv).unwrap()
    );
    for (field, value) in [
        ("buildversion", serde_json::json!("23F73")),
        ("buildversion", serde_json::Value::Null),
        ("version", serde_json::json!("26.4")),
        ("version", serde_json::json!("26.5.1")),
        ("supportedDeviceTypes", serde_json::json!([])),
    ] {
        let mut conflicting = builds.clone();
        conflicting["runtimes"][1][field] = value;
        assert!(matches!(
            validate_pin_inventory(&pin, &conflicting.to_string()),
            Err(EnvError::Failed(_))
        ));
    }
    let dup_devicetypes = r#"{
        "devicetypes": [
            {"identifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro", "name": "iPhone 17 Pro"},
            {"identifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro", "name": "Other"}
        ],
        "runtimes": [{
            "identifier": "com.apple.CoreSimulator.SimRuntime.iOS-26-5",
            "version": "26.5",
            "isAvailable": true,
            "supportedDeviceTypes": [{"identifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro"}]
        }]
    }"#;
    assert!(matches!(
        validate_pin_inventory(&pin, dup_devicetypes),
        Err(EnvError::Failed(_))
    ));
    assert!(matches!(
        validate_pin_inventory(&pin, &inv.replace("true", "\"true\"")),
        Err(EnvError::Failed(_))
    ));
    assert!(matches!(
        validate_pin_inventory(&pin, &inv.replace("\"isAvailable\": true,", "")),
        Err(EnvError::Failed(_))
    ));
    assert!(matches!(
        validate_pin_inventory(&pin, "{not json"),
        Err(EnvError::Failed(_))
    ));
    assert!(matches!(
        validate_pin_inventory(&pin, "{}"),
        Err(EnvError::Failed(_))
    ));

    let udid = "11111111-2222-3333-4444-555555555555";
    let udid_lower = "11111111-2222-3333-4444-5555555555aa";
    let udid_upper = "11111111-2222-3333-4444-5555555555AA";
    let devices = format!(
        r#"{{
            "devices": {{
                "com.apple.CoreSimulator.SimRuntime.iOS-26-5": [{{
                    "udid": "{udid}",
                    "name": "exact3-store-durability-99-1",
                    "state": "Booted",
                    "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro",
                    "dataPath": "/tmp/sim/{udid}/data"
                }}]
            }}
        }}"#
    );
    assert_eq!(
        find_booted_device_data_path(&pin, &devices, udid).unwrap(),
        PathBuf::from(format!("/tmp/sim/{udid}/data"))
    );
    assert!(
        find_booted_device_data_path(&pin, &devices.replace("Booted", "Shutdown"), udid).is_err()
    );
    assert!(find_booted_device_data_path(
        &pin,
        &devices.replace(&format!("/tmp/sim/{udid}/data"), "relative/data"),
        udid
    )
    .is_err());
    assert!(find_booted_device_data_path(&pin, &devices, "UDID-2").is_err());

    // Duplicate case-insensitive UUID across runtimes, shutdown rows, wrong-type rows, or
    // malformed sibling runtimes must all be refused by find_booted_device_data_path.
    let dup_cross_runtime = format!(
        r#"{{
            "devices": {{
                "com.apple.CoreSimulator.SimRuntime.iOS-26-5": [{{
                    "udid": "{udid_lower}",
                    "state": "Booted",
                    "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro",
                    "dataPath": "/tmp/sim/{udid_lower}/data"
                }}],
                "com.apple.CoreSimulator.SimRuntime.iOS-26-4": [{{
                    "udid": "{udid_upper}",
                    "state": "Shutdown",
                    "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro",
                    "dataPath": "/tmp/sim/other/data"
                }}]
            }}
        }}"#
    );
    assert!(find_booted_device_data_path(&pin, &dup_cross_runtime, udid_lower).is_err());
    let dup_shutdown_same_runtime = format!(
        r#"{{
            "devices": {{
                "com.apple.CoreSimulator.SimRuntime.iOS-26-5": [
                    {{
                        "udid": "{udid}",
                        "state": "Booted",
                        "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro",
                        "dataPath": "/tmp/sim/{udid}/data"
                    }},
                    {{
                        "udid": "{udid}",
                        "state": "Shutdown",
                        "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-16",
                        "dataPath": "/tmp/sim/other/data"
                    }}
                ]
            }}
        }}"#
    );
    assert!(find_booted_device_data_path(&pin, &dup_shutdown_same_runtime, udid).is_err());
    let malformed_sibling = format!(
        r#"{{
            "devices": {{
                "com.apple.CoreSimulator.SimRuntime.iOS-26-5": [{{
                    "udid": "{udid}",
                    "state": "Booted",
                    "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro",
                    "dataPath": "/tmp/sim/{udid}/data"
                }}],
                "com.apple.CoreSimulator.SimRuntime.iOS-26-4": {{"bad": true}}
            }}
        }}"#
    );
    assert!(find_booted_device_data_path(&pin, &malformed_sibling, udid).is_err());

    verify_created_device(&pin, &devices, udid, "exact3-store-durability-99-1").unwrap();
    assert_eq!(
        find_unique_created_device_by_name(&pin, &devices, "exact3-store-durability-99-1").unwrap(),
        Some(udid.to_owned())
    );
    assert_eq!(
        find_unique_created_device_by_name(&pin, &devices, "missing-name").unwrap(),
        None
    );
    assert_eq!(
        extract_candidate_create_udid(&format!("{udid}\nextra warning line\n")),
        Some(udid)
    );
    assert_eq!(
        extract_candidate_create_udid(&format!("{udid}\n{udid_lower}\n")),
        None
    );
    assert_eq!(extract_candidate_create_udid("not-a-uuid"), None);
    assert!(
        verify_created_device(&pin, &devices, "booted", "exact3-store-durability-99-1").is_err()
    );
    assert!(verify_created_device(&pin, &devices, udid, "other-name").is_err());
    let dup_uuid = format!(
        r#"{{
            "devices": {{
                "com.apple.CoreSimulator.SimRuntime.iOS-26-5": [
                    {{
                        "udid": "{udid}",
                        "name": "exact3-store-durability-99-1",
                        "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro"
                    }},
                    {{
                        "udid": "{udid}",
                        "name": "foreign-device",
                        "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro"
                    }}
                ]
            }}
        }}"#
    );
    assert!(verify_created_device(&pin, &dup_uuid, udid, "exact3-store-durability-99-1").is_err());

    assert!(device_exists_in_inventory(&devices, udid).unwrap());
    assert!(!device_exists_in_inventory(&devices, "22222222-2222-3333-4444-555555555555").unwrap());
    let lower_devices = format!(
        r#"{{"devices": {{"com.apple.CoreSimulator.SimRuntime.iOS-26-5": [{{"udid": "{udid_lower}"}}]}}}}"#
    );
    assert!(device_exists_in_inventory(&lower_devices, udid_upper).unwrap());
    assert!(device_exists_in_inventory(
        r#"{"devices": {"com.apple.CoreSimulator.SimRuntime.iOS-26-5": [{"udid": ""}]}}"#,
        udid
    )
    .is_err());
    assert!(device_exists_in_inventory(
        r#"{"devices": {"com.apple.CoreSimulator.SimRuntime.iOS-26-5": [{"udid": "not-a-uuid"}]}}"#,
        udid
    )
    .is_err());
    let malformed_map = format!(
        r#"{{"devices": {{"com.apple.CoreSimulator.SimRuntime.iOS-26-5": {{"udid": "{udid}"}}}}}}"#
    );
    assert!(device_exists_in_inventory(&malformed_map, udid).is_err());
    let malformed_row =
        r#"{"devices": {"com.apple.CoreSimulator.SimRuntime.iOS-26-5": [{"udid": 123}]}}"#;
    assert!(device_exists_in_inventory(malformed_row, udid).is_err());
}

#[test]
fn cargo_requires_both_test_binaries_from_one_complete_build() {
    let lib = r#"{"reason":"compiler-artifact","profile":{"test":true},"executable":"/lib","target":{"name":"exact_store_file_host","kind":["lib"]}}"#;
    let test = r#"{"reason":"compiler-artifact","profile":{"test":true},"executable":"/probe","target":{"name":"defect_store_durability_ios_simulator","kind":["test"]}}"#;
    let done = r#"{"reason":"build-finished","success":true}"#;
    let output = format!("{lib}\n{test}\n{done}\n");
    assert_eq!(
        parse_cargo_artifact_binaries(&output),
        Ok((PathBuf::from("/lib"), PathBuf::from("/probe")))
    );
    for bad in [
        output.replace(done, ""),
        output.replace(done, r#"{"reason":"build-finished","success":false}"#),
        output.replace("/probe", "relative"),
        output.replace("/lib", "/probe"),
        output.replace(r#"["lib"]"#, r#"["lib",null]"#),
        output.replace(r#""/lib""#, r#""/lib","executable":"/other""#),
        format!("{lib}\n{output}"),
        format!("null\n{output}"),
        format!("{output}{test}\n"),
    ] {
        assert!(parse_cargo_artifact_binaries(&bad).is_err(), "{bad}");
    }
}

#[test]
fn cargo_json_error_formatter_extracts_rendered_compiler_messages() {
    let stdout = r#"{"reason":"compiler-message","message":{"rendered":"error[E0425]: cannot find value `x`"}}"#;
    let formatted = format_cargo_json_errors(stdout, "error: could not compile");
    assert!(formatted.contains("error[E0425]"), "{formatted}");
    assert!(formatted.contains("could not compile"), "{formatted}");
}

#[test]
fn bounded_command_respects_deadline_with_inherited_fds() {
    let dir = tempfile::tempdir().expect("create bounded-command test tempdir");
    let pid_file = dir.path().join("grandchild.pid");
    let mut cmd = Command::new("/bin/sh");
    cmd.args([
        "-c",
        "sleep 30 & echo $! > \"$1\"; exec sleep 30",
        "_",
        pid_file.to_str().expect("utf8 pid file path"),
    ]);
    let started = Instant::now();
    let err = run_command_bounded(cmd, "inherited-fd-timeout", Duration::from_millis(120))
        .expect_err("stalled command must fail on deadline");
    let elapsed = started.elapsed();
    if let Ok(raw) = fs::read_to_string(&pid_file) {
        if let Ok(pid) = raw.trim().parse::<i32>() {
            if let Some(pid) = rustix::process::Pid::from_raw(pid) {
                let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
            }
        }
    }
    assert!(err.contains("deadline"), "{err}");
    assert!(
        elapsed < Duration::from_secs(2),
        "bounded capture blocked waiting on grandchild fds: {elapsed:?}"
    );
}

#[test]
fn toolchain_and_borrowed_env_classification_is_strict() {
    assert!(is_guard_refusal(&CommandOutput {
        code: Some(125),
        success: false,
        stdout: String::new(),
        stderr: String::new(),
    }));
    assert!(is_guard_refusal(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "simulator-unreserved: declare simulator".to_owned(),
    }));
    assert!(!is_guard_refusal(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: unable to find utility \"simctl\"".to_owned(),
    }));
    assert!(is_missing_xcrun_tool(&CommandOutput {
        code: Some(72),
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH"
            .to_owned(),
    }));
    assert!(!is_missing_xcrun_tool(&CommandOutput {
        code: Some(72),
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH\nNo space left on device".to_owned(),
    }));
    assert!(!is_missing_xcrun_tool(&CommandOutput {
        code: Some(72),
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH\nposix_spawn: Resource temporarily unavailable".to_owned(),
    }));
    assert!(!is_missing_xcrun_tool(&CommandOutput {
        code: Some(72),
        success: false,
        stdout: "unexpected".to_owned(),
        stderr: "xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH"
            .to_owned(),
    }));
    assert!(!is_missing_xcrun_tool(&CommandOutput {
        code: Some(69),
        success: false,
        stdout: String::new(),
        stderr: "You have not agreed to the Xcode license agreements.".to_owned(),
    }));
    assert!(!is_missing_xcrun_tool(&CommandOutput {
        code: Some(69),
        success: false,
        stdout: String::new(),
        stderr: "You have not agreed to the Xcode license agreements.\nxcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH".to_owned(),
    }));
    assert!(!is_missing_xcrun_tool(&CommandOutput {
        code: None,
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH"
            .to_owned(),
    }));
    assert!(is_missing_ios_sim_sdk(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: SDK \"iphonesimulator\" cannot be located".to_owned(),
    }));
    assert!(!is_missing_ios_sim_sdk(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: SDK \"iphonesimulator\" cannot be located\nNo space left on device"
            .to_owned(),
    }));
    assert!(!is_missing_ios_sim_sdk(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: "unexpected".to_owned(),
        stderr: "xcrun: error: SDK \"iphonesimulator\" cannot be located".to_owned(),
    }));
    assert!(!is_missing_ios_sim_sdk(&CommandOutput {
        code: None,
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: SDK \"iphonesimulator\" cannot be located".to_owned(),
    }));
    assert!(!is_missing_ios_sim_sdk(&CommandOutput {
        code: Some(69),
        success: false,
        stdout: String::new(),
        stderr: "You have not agreed to the Xcode license agreements.\nxcrun: error: SDK \"iphonesimulator\" cannot be located".to_owned(),
    }));
    assert!(!is_missing_ios_sim_sdk(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: xcrun cache file cannot be found".to_owned(),
    }));
    assert!(!is_missing_ios_sim_sdk(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "generic error: some unrelated item cannot be found".to_owned(),
    }));

    assert!(!is_missing_xcrun_tool(&CommandOutput {
        code: Some(72),
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH\nxcode-select: note: No space left on device".to_owned(),
    }));
    assert!(!is_missing_xcrun_tool(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: invalid active developer path (/Library/Developer/CommandLineTools), missing xcrun at: /x/xcrun; No space left on device".to_owned(),
    }));
    assert!(!is_missing_xcrun_tool(&CommandOutput {
        code: Some(72),
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH\nSee `man xcode-select` -- posix_spawn failed: Resource temporarily unavailable".to_owned(),
    }));
    assert!(is_missing_ios_sim_sdk(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "xcodebuild: error: SDK \"iphonesimulator\" cannot be located.\nxcrun: error: unable to lookup item 'Path' in SDK 'iphonesimulator'".to_owned(),
    }));
    assert!(!is_missing_ios_sim_sdk(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "xcrun: error: SDK \"iphonesimulator\" cannot be located\nxcode-select: note: disk I/O full ENOSPC".to_owned(),
    }));
    assert!(validate_single_abs_path("/usr/lib/rustlib\n", "libdir").is_ok());
    assert!(matches!(
        validate_single_abs_path("relative/libdir\n", "libdir"),
        Err(EnvError::Failed(_))
    ));
    assert!(matches!(
        validate_single_abs_path("warning: extra\n/usr/lib/rustlib\n", "libdir"),
        Err(EnvError::Failed(_))
    ));
    assert!(matches!(
        validate_single_abs_path("\n/Applications/Xcode.app/SDK\n\n", "sdk"),
        Err(EnvError::Failed(_))
    ));

    // Guard and operational errors take precedence over already-booted / already-shutdown fallbacks,
    // and only the recognized CoreSimulator already-in-state error shape is accepted.
    assert!(simctl_boot_ok(&CommandOutput {
        code: Some(149),
        success: false,
        stdout: String::new(),
        stderr: "An error was encountered processing the command (domain=com.apple.CoreSimulator.SimError, code=149):\nUnable to boot device in current state: Booted".to_owned(),
    }));
    assert!(simctl_boot_ok(&CommandOutput {
        code: Some(149),
        success: false,
        stdout: String::new(),
        stderr: "Unable to boot device in current state: Booted".to_owned(),
    }));
    assert!(!simctl_boot_ok(&CommandOutput {
        code: Some(125),
        success: false,
        stdout: String::new(),
        stderr: "Unable to boot device in current state: Booted".to_owned(),
    }));
    assert!(!simctl_boot_ok(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "permission denied\nUnable to boot device in current state: Booted".to_owned(),
    }));
    assert!(!simctl_boot_ok(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "Input/output error\nUnable to boot device in current state: Booted".to_owned(),
    }));
    for bad_boot in [
        CommandOutput {
            code: None,
            success: false,
            stdout: String::new(),
            stderr: "Unable to boot device in current state: Booted".to_owned(),
        },
        CommandOutput {
            code: Some(149),
            success: false,
            stdout: String::new(),
            stderr: "An error was encountered processing the command (domain=com.apple.CoreSimulator.SimError, code=disk full):\nUnable to boot device in current state: Booted".to_owned(),
        },
        CommandOutput {
            code: Some(149),
            success: false,
            stdout: String::new(),
            stderr: "An error was encountered processing the command (domain=com.apple.CoreSimulator.SimError, code=149) extra):\nUnable to boot device in current state: Booted".to_owned(),
        },
        CommandOutput {
            code: Some(149),
            success: false,
            stdout: String::new(),
            stderr: "Unable to boot device in current state: Booted\nAn error was encountered processing the command (domain=com.apple.CoreSimulator.SimError, code=149):".to_owned(),
        },
        CommandOutput {
            code: Some(149),
            success: false,
            stdout: " ".to_owned(),
            stderr: "Unable to boot device in current state: Booted".to_owned(),
        },
        CommandOutput {
            code: Some(149),
            success: false,
            stdout: "unexpected\n".to_owned(),
            stderr: "Unable to boot device in current state: Booted".to_owned(),
        },
        CommandOutput {
            code: Some(149),
            success: false,
            stdout: String::new(),
            stderr: "An error was encountered processing the command (domain=com.apple.CoreSimulator.SimError, code=149):\nAn error was encountered processing the command (domain=com.apple.CoreSimulator.SimError, code=149):\nUnable to boot device in current state: Booted".to_owned(),
        },
    ] {
        assert!(!simctl_boot_ok(&bad_boot), "{bad_boot:?}");
    }
    assert!(simctl_shutdown_ok(&CommandOutput {
        code: Some(149),
        success: false,
        stdout: String::new(),
        stderr: "An error was encountered processing the command (domain=com.apple.CoreSimulator.SimError, code=149):\nUnable to shutdown device in current state: Shutdown".to_owned(),
    }));
    assert!(!simctl_shutdown_ok(&CommandOutput {
        code: Some(149),
        success: false,
        stdout: "\n".to_owned(),
        stderr: "Unable to shutdown device in current state: Shutdown".to_owned(),
    }));
    assert!(!simctl_shutdown_ok(&CommandOutput {
        code: Some(149),
        success: false,
        stdout: "unexpected\n".to_owned(),
        stderr: "Unable to shutdown device in current state: Shutdown".to_owned(),
    }));
    assert!(!simctl_shutdown_ok(&CommandOutput {
        code: None,
        success: false,
        stdout: String::new(),
        stderr: "Unable to shutdown device in current state: Shutdown".to_owned(),
    }));
    assert!(!simctl_shutdown_ok(&CommandOutput {
        code: Some(149),
        success: false,
        stdout: String::new(),
        stderr: "An error was encountered processing the command (domain=com.apple.CoreSimulator.SimError, code=disk full):\nUnable to shutdown device in current state: Shutdown".to_owned(),
    }));
    assert!(simctl_shutdown_ok(&CommandOutput {
        code: Some(149),
        success: false,
        stdout: String::new(),
        stderr: "Unable to shutdown device in current state: Shutdown".to_owned(),
    }));
    assert!(!simctl_shutdown_ok(&CommandOutput {
        code: Some(125),
        success: false,
        stdout: String::new(),
        stderr: "Unable to shutdown device in current state: Shutdown".to_owned(),
    }));
    assert!(!simctl_shutdown_ok(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "permission denied\nUnable to shutdown device in current state: Shutdown"
            .to_owned(),
    }));
    assert!(!simctl_shutdown_ok(&CommandOutput {
        code: Some(1),
        success: false,
        stdout: String::new(),
        stderr: "Input/output error\nUnable to shutdown device in current state: Shutdown"
            .to_owned(),
    }));

    assert_eq!(
        parse_borrowed_simulator_value(Err(VarError::NotPresent)),
        Ok(None)
    );
    assert_eq!(
        parse_borrowed_simulator_value(Ok(" 11111111-2222-3333-4444-555555555555 ".to_owned())),
        Ok(Some("11111111-2222-3333-4444-555555555555".to_owned()))
    );
    assert!(parse_borrowed_simulator_value(Ok("   ".to_owned())).is_err());
    assert!(parse_borrowed_simulator_value(Ok("booted".to_owned())).is_err());
    assert!(
        parse_borrowed_simulator_value(Err(VarError::NotUnicode(std::ffi::OsString::new())))
            .is_err()
    );
}

#[test]
fn target_std_libdir_and_sim_tmp_dir_fail_closed() {
    let dir = tempfile::tempdir().expect("create libdir test tempdir");
    assert!(matches!(
        check_target_std_libdir(&dir.path().join("missing")),
        Err(EnvError::Unavailable(_))
    ));
    assert!(matches!(
        check_target_std_libdir(dir.path()),
        Err(EnvError::Unavailable(_))
    ));

    let libdir = dir.path().join("lib");
    fs::create_dir(&libdir).expect("create libdir");
    fs::write(libdir.join("libstd-mock.rlib"), b"").expect("write mock libstd");
    check_target_std_libdir(&libdir).expect("readable libstd must pass");

    // Readable-but-non-searchable (0o400) libdir yields EACCES on stat and must fail hard, not exit 77.
    fs::set_permissions(&libdir, fs::Permissions::from_mode(0o400)).expect("chmod 0400");
    let non_searchable = check_target_std_libdir(&libdir);
    fs::set_permissions(&libdir, fs::Permissions::from_mode(0o700)).expect("restore 0700");
    if rustix::process::geteuid().as_raw() != 0 {
        assert!(
            matches!(non_searchable, Err(EnvError::Failed(_))),
            "expected Failed on 0o400 libdir, got {non_searchable:?}"
        );
    }

    let missing_data = dir.path().join("no-such-device").join("data");
    assert!(simulator_tempdir(&missing_data).is_err());
    assert!(
        !dir.path().join("no-such-device").exists(),
        "missing dataPath ancestors must not be created"
    );

    let file_data = dir.path().join("not-a-dir");
    fs::write(&file_data, b"").expect("write file");
    assert!(simulator_tempdir(&file_data).is_err());

    let valid_data = dir.path().join("valid-data");
    fs::create_dir(&valid_data).expect("create valid dataPath");
    let created = simulator_tempdir(&valid_data).expect("create simulator tempdir");
    let created_path = created.path().to_path_buf();
    assert!(created_path.is_dir());
    created.close().expect("remove simulator tempdir");
    assert!(!created_path.exists());

    let file_tmp_data = dir.path().join("file-tmp-data");
    fs::create_dir(&file_tmp_data).expect("create file-tmp dataPath");
    fs::write(file_tmp_data.join("tmp"), b"").expect("write non-dir tmp");
    assert!(simulator_tempdir(&file_tmp_data).is_err());
}

#[test]
fn unverified_and_fallback_device_cleanup_verifies_deletion() {
    let pin = SimulatorPin {
        runtime: "com.apple.CoreSimulator.SimRuntime.iOS-26-5".to_owned(),
        device_type: "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro".to_owned(),
    };
    let own_udid = "11111111-2222-3333-4444-555555555555";
    let foreign_udid = "99999999-2222-3333-4444-555555555555";
    let name = "exact3-store-durability-42-1";
    let empty_inv = format!(r#"{{"devices": {{"{}": []}}}}"#, pin.runtime);
    let owned_inv = format!(
        r#"{{"devices": {{"{}": [{{"udid": "{own_udid}", "name": "{name}", "deviceTypeIdentifier": "{}", "state": "Shutdown", "isAvailable": true}}]}}}}"#,
        pin.runtime, pin.device_type
    );
    let foreign_inv = format!(
        r#"{{"devices": {{"{}": [{{"udid": "{foreign_udid}", "name": "Foreign Phone", "deviceTypeIdentifier": "{}", "state": "Booted", "isAvailable": true}}]}}}}"#,
        pin.runtime, pin.device_type
    );
    let ok = |stdout: String| {
        Ok(CommandOutput {
            code: Some(0),
            success: true,
            stdout,
            stderr: String::new(),
        })
    };

    let empty_pre = BTreeSet::new();
    // 1. Name lookup Ok(None) with foreign candidate UUID: no delete, may remain does not cite foreign UUID.
    let mut calls = Vec::new();
    let msg = cleanup_unverified_created_device_with(
        &pin,
        Some(foreign_udid),
        name,
        &empty_pre,
        "create failed".to_owned(),
        &mut |args, _| {
            calls.push(args.join(" "));
            ok(foreign_inv.clone())
        },
    );
    assert_eq!(calls, vec!["list devices -j"]);
    assert!(msg.contains("may remain"), "{msg}");
    assert!(msg.contains(name), "{msg}");
    assert!(
        !msg.contains(&format!("simulator {foreign_udid} ({name}) may remain")),
        "{msg}"
    );

    // 1b. Pre-existing UUID matching generated name and pin is never shut down or deleted.
    let mut pre_calls = Vec::new();
    let preexisting = BTreeSet::from([own_udid.to_ascii_lowercase()]);
    let pre_msg = cleanup_unverified_created_device_with(
        &pin,
        None,
        name,
        &preexisting,
        "create failed".to_owned(),
        &mut |args, _| {
            pre_calls.push(args.join(" "));
            ok(owned_inv.clone())
        },
    );
    assert_eq!(pre_calls, vec!["list devices -j"]);
    assert!(
        pre_msg.contains("pre-existed before simctl create"),
        "{pre_msg}"
    );

    // 2. Owned device found by name after timed-out create (candidate=None), deleted and verified absent.
    let mut calls = Vec::new();
    let mut list_count = 0usize;
    let msg = cleanup_unverified_created_device_with(
        &pin,
        None,
        name,
        &empty_pre,
        "simctl create exceeded 60s deadline".to_owned(),
        &mut |args, _| {
            calls.push(args.join(" "));
            if args == ["list", "devices", "-j"] {
                list_count += 1;
                if list_count == 1 {
                    ok(owned_inv.clone())
                } else {
                    ok(empty_inv.clone())
                }
            } else {
                ok(String::new())
            }
        },
    );
    assert_eq!(
        calls,
        vec![
            "list devices -j".to_owned(),
            format!("shutdown {own_udid}"),
            format!("delete {own_udid}"),
            "list devices -j".to_owned(),
        ]
    );
    assert!(
        msg.contains(&format!("deleted simulator {own_udid} found by name")),
        "{msg}"
    );
    assert!(!msg.contains("may remain"), "{msg}");

    // 3. Delete reports success, but post-delete inventory still lists the owned device -> remained + may remain.
    let msg = cleanup_unverified_created_device_with(
        &pin,
        Some(own_udid),
        name,
        &empty_pre,
        "boot failed".to_owned(),
        &mut |args, _| {
            if args == ["list", "devices", "-j"] {
                ok(owned_inv.clone())
            } else {
                ok(String::new())
            }
        },
    );
    assert!(msg.contains("remained in inventory after delete"), "{msg}");
    assert!(
        msg.contains(&format!("simulator {own_udid} ({name}) may remain")),
        "{msg}"
    );

    // 4. Fallback Drop cleanup verifies deletion and warns when the device remains.
    let warnings = fallback_cleanup_device_with(own_udid, &mut |args, _| {
        if args == ["list", "devices", "-j"] {
            ok(owned_inv.clone())
        } else {
            ok(String::new())
        }
    });
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("remained in inventory after delete")),
        "{warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.contains(&format!("simulator {own_udid} may remain"))),
        "{warnings:?}"
    );
    let clean_warnings = fallback_cleanup_device_with(own_udid, &mut |args, _| {
        if args == ["list", "devices", "-j"] {
            ok(empty_inv.clone())
        } else {
            ok(String::new())
        }
    });
    assert!(clean_warnings.is_empty(), "{clean_warnings:?}");

    // 5. Fallback Drop cleanup still checks inventory when delete fails.
    let fail_delete_absent = fallback_cleanup_device_with(own_udid, &mut |args, _| {
        if args == ["delete", own_udid] {
            Ok(CommandOutput {
                code: Some(1),
                success: false,
                stdout: String::new(),
                stderr: "Invalid device\n".to_owned(),
            })
        } else if args == ["list", "devices", "-j"] {
            ok(empty_inv.clone())
        } else {
            ok(String::new())
        }
    });
    assert!(
        fail_delete_absent
            .iter()
            .any(|w| w.contains("fallback simctl delete")),
        "{fail_delete_absent:?}"
    );
    assert!(
        !fail_delete_absent.iter().any(|w| w.contains("may remain")),
        "{fail_delete_absent:?}"
    );
    let fail_delete_remains = fallback_cleanup_device_with(own_udid, &mut |args, _| {
        if args == ["delete", own_udid] {
            Ok(CommandOutput {
                code: Some(1),
                success: false,
                stdout: String::new(),
                stderr: "busy\n".to_owned(),
            })
        } else if args == ["list", "devices", "-j"] {
            ok(owned_inv.clone())
        } else {
            ok(String::new())
        }
    });
    assert!(
        fail_delete_remains
            .iter()
            .any(|w| w.contains("remained in inventory after delete")),
        "{fail_delete_remains:?}"
    );
    assert!(
        fail_delete_remains
            .iter()
            .any(|w| w.contains(&format!("simulator {own_udid} may remain"))),
        "{fail_delete_remains:?}"
    );

    // 6. Duplicate verify_err and find_err diagnostics are deduplicated against prior errors.
    let verify_err_text = verify_created_device(&pin, &foreign_inv, foreign_udid, name)
        .expect_err("foreign device must fail verification");
    assert!(
        verify_err_text.starts_with("candidate simulator "),
        "{verify_err_text}"
    );
    let dedup_verify = cleanup_unverified_created_device_with(
        &pin,
        Some(foreign_udid),
        name,
        &empty_pre,
        verify_err_text.clone(),
        &mut |_, _| ok(foreign_inv.clone()),
    );
    assert_eq!(
        dedup_verify.matches(&verify_err_text).count(),
        1,
        "{dedup_verify}"
    );

    let duplicate_key_inv = format!(
        r#"{{"devices":{{"{rt}":[{{"udid":"{own_udid}","name":"other","name":"{name}","deviceTypeIdentifier":"{dt}","state":"Booted","dataPath":"/tmp/a"}}]}}}}"#,
        rt = pin.runtime,
        dt = pin.device_type,
    );
    let dup_err = verify_created_device(&pin, &duplicate_key_inv, own_udid, name)
        .expect_err("duplicate JSON name key must fail");
    assert!(dup_err.contains("duplicate JSON object key"), "{dup_err}");
    let dedup_find = cleanup_unverified_created_device_with(
        &pin,
        Some(own_udid),
        name,
        &empty_pre,
        dup_err.clone(),
        &mut |_, _| ok(duplicate_key_inv.clone()),
    );
    assert_eq!(dedup_find.matches(&dup_err).count(), 1, "{dedup_find}");
    assert!(
        !dedup_find.contains("cleanup name fallback check failed"),
        "{dedup_find}"
    );

    // 7. Duplicate JSON keys (including Unicode-escaped duplicates and duplicate runtime/udid keys)
    // are rejected across every simctl JSON inventory parser, while valid sibling/escaped strings pass.
    let dup_unicode_name = format!(
        r#"{{"devices":{{"{rt}":[{{"udid":"{own_udid}","name":"other","na\u006de":"{name}","deviceTypeIdentifier":"{dt}"}}]}}}}"#,
        rt = pin.runtime,
        dt = pin.device_type,
    );
    assert!(verify_created_device(&pin, &dup_unicode_name, own_udid, name).is_err());
    assert!(find_unique_created_device_by_name(&pin, &dup_unicode_name, name).is_err());

    let dup_runtime_inv = format!(
        r#"{{"devices":{{"{rt}":[{{"udid":"{own_udid}","name":"{name}","deviceTypeIdentifier":"{dt}"}}],"{rt}":[]}}}}"#,
        rt = pin.runtime,
        dt = pin.device_type,
    );
    assert!(device_exists_in_inventory(&dup_runtime_inv, own_udid).is_err());

    let dup_runtime_booted_inv = format!(
        r#"{{"devices":{{"{rt}":[],"{rt}":[{{"udid":"{own_udid}","name":"{name}","deviceTypeIdentifier":"{dt}","state":"Booted","dataPath":"/tmp/a"}}]}}}}"#,
        rt = pin.runtime,
        dt = pin.device_type,
    );
    assert!(find_booted_device_data_path(&pin, &dup_runtime_booted_inv, own_udid).is_err());

    let dup_udid_inv = format!(
        r#"{{"devices":{{"{rt}":[{{"udid":"{own_udid}","udid":"{foreign_udid}","name":"{name}","deviceTypeIdentifier":"{dt}"}}]}}}}"#,
        rt = pin.runtime,
        dt = pin.device_type,
    );
    assert!(device_exists_in_inventory(&dup_udid_inv, own_udid).is_err());

    let dup_pin_inv = format!(
        r#"{{"runtimes":[{{"identifier":"{rt}","isAvailable":false,"isAvailable":true,"version":"26.5","supportedDeviceTypes":[{{"identifier":"{dt}"}}]}}],"devicetypes":[{{"identifier":"{dt}","name":"iPhone 17 Pro"}}]}}"#,
        rt = pin.runtime,
        dt = pin.device_type,
    );
    assert!(matches!(
        validate_pin_inventory(&pin, &dup_pin_inv),
        Err(EnvError::Failed(_))
    ));
    let dup_devicetype_unicode = format!(
        r#"{{"runtimes":[{{"identifier":"{rt}","isAvailable":true,"version":"26.5","supportedDeviceTypes":[{{"identifier":"{dt}"}}]}}],"devicetypes":[{{"identifier":"{dt}","name":"A","n\u0061me":"iPhone 17 Pro"}}]}}"#,
        rt = pin.runtime,
        dt = pin.device_type,
    );
    assert!(matches!(
        validate_pin_inventory(&pin, &dup_devicetype_unicode),
        Err(EnvError::Failed(_))
    ));

    // 8. Delete error + confirmed absent clears ownership in dispose_owned_device_with and
    // records confirmed absence in cleanup_unverified_created_device_with.
    let mut owns = true;
    let dispose_err = dispose_owned_device_with(own_udid, &mut owns, &mut |args, _| {
        if args == ["delete", own_udid] {
            Ok(CommandOutput {
                code: Some(1),
                success: false,
                stdout: String::new(),
                stderr: "Invalid device\n".to_owned(),
            })
        } else if args == ["list", "devices", "-j"] {
            ok(empty_inv.clone())
        } else {
            ok(String::new())
        }
    })
    .expect_err("delete failure must still return Err");
    assert!(!owns, "confirmed-absent device must disarm Drop retry");
    assert!(
        dispose_err.contains(&format!(
            "verified simulator {own_udid} is absent in inventory"
        )),
        "{dispose_err}"
    );
    let mut owns_present = true;
    let dispose_still_present =
        dispose_owned_device_with(own_udid, &mut owns_present, &mut |args, _| {
            if args == ["delete", own_udid] {
                Ok(CommandOutput {
                    code: Some(1),
                    success: false,
                    stdout: String::new(),
                    stderr: "busy\n".to_owned(),
                })
            } else if args == ["list", "devices", "-j"] {
                ok(owned_inv.clone())
            } else {
                ok(String::new())
            }
        })
        .expect_err("delete failure with present device must return Err");
    assert!(
        owns_present,
        "still-present device must keep Drop retry armed"
    );
    assert!(
        dispose_still_present.contains("remained in inventory"),
        "{dispose_still_present}"
    );

    let mut list_n = 0usize;
    let cleanup_delete_absent = cleanup_unverified_created_device_with(
        &pin,
        Some(own_udid),
        name,
        &empty_pre,
        "boot failed".to_owned(),
        &mut |args, _| {
            if args == ["list", "devices", "-j"] {
                list_n += 1;
                if list_n == 1 {
                    ok(owned_inv.clone())
                } else {
                    ok(empty_inv.clone())
                }
            } else if args == ["delete", own_udid] {
                Ok(CommandOutput {
                    code: Some(1),
                    success: false,
                    stdout: String::new(),
                    stderr: "Invalid device\n".to_owned(),
                })
            } else {
                ok(String::new())
            }
        },
    );
    assert!(
        cleanup_delete_absent.contains(&format!(
            "verified simulator {own_udid} is absent after delete error"
        )),
        "{cleanup_delete_absent}"
    );
    assert!(
        !cleanup_delete_absent.contains("may remain"),
        "{cleanup_delete_absent}"
    );

    // 9. Strict UTF-8 capture rejects invalid UTF-8 bytes in subprocess stdout and stderr.
    let mut invalid_utf8 = Command::new("/bin/sh");
    invalid_utf8.args(["-c", "printf '\\377'"]);
    let utf8_err = run_command_bounded(invalid_utf8, "non-utf8 stdout", Duration::from_secs(5))
        .expect_err("invalid UTF-8 stdout must fail closed");
    assert!(utf8_err.contains("non-UTF-8 stdout"), "{utf8_err}");
    let mut invalid_utf8_err = Command::new("/bin/sh");
    invalid_utf8_err.args(["-c", "printf '\\377' >&2"]);
    let stderr_utf8_err =
        run_command_bounded(invalid_utf8_err, "non-utf8 stderr", Duration::from_secs(5))
            .expect_err("invalid UTF-8 stderr must fail closed");
    assert!(
        stderr_utf8_err.contains("non-UTF-8 stderr"),
        "{stderr_utf8_err}"
    );

    // 10. Unavailable booted devices, non-boolean isAvailable, and duplicate sibling UUIDs fail closed.
    let unavail_booted = format!(
        r#"{{"devices":{{"{rt}":[{{"udid":"{own_udid}","name":"{name}","deviceTypeIdentifier":"{dt}","state":"Booted","isAvailable":false,"dataPath":"/tmp/a"}}]}}}}"#,
        rt = pin.runtime,
        dt = pin.device_type,
    );
    assert!(find_booted_device_data_path(&pin, &unavail_booted, own_udid).is_err());
    let bad_avail_inv = format!(
        r#"{{"devices":{{"{rt}":[{{"udid":"{own_udid}","name":"{name}","deviceTypeIdentifier":"{dt}","state":"Booted","isAvailable":"yes","dataPath":"/tmp/a"}}]}}}}"#,
        rt = pin.runtime,
        dt = pin.device_type,
    );
    assert!(find_booted_device_data_path(&pin, &bad_avail_inv, own_udid).is_err());
    let dup_sibling_inv = format!(
        r#"{{"devices":{{"{rt}":[{{"udid":"{foreign_udid}","name":"A","deviceTypeIdentifier":"{dt}"}},{{"udid":"{foreign_udid}","name":"B","deviceTypeIdentifier":"{dt}"}},{{"udid":"{own_udid}","name":"{name}","deviceTypeIdentifier":"{dt}","state":"Booted","dataPath":"/tmp/a"}}]}}}}"#,
        rt = pin.runtime,
        dt = pin.device_type,
    );
    assert!(find_booted_device_data_path(&pin, &dup_sibling_inv, own_udid).is_err());
    assert!(device_exists_in_inventory(&dup_sibling_inv, own_udid).is_err());

    let valid_siblings_and_escaped = format!(
        r#"{{"devices":{{"{rt}":[{{"udid":"{foreign_udid}","name":"{{\"a\":1,\"a\":2}}","deviceTypeIdentifier":"{dt}"}},{{"udid":"{own_udid}","name":"{name}","deviceTypeIdentifier":"{dt}"}}]}}}}"#,
        rt = pin.runtime,
        dt = pin.device_type,
    );
    assert!(verify_created_device(&pin, &valid_siblings_and_escaped, own_udid, name).is_ok());
    assert_eq!(
        device_exists_in_inventory(&valid_siblings_and_escaped, own_udid),
        Ok(true)
    );
}
