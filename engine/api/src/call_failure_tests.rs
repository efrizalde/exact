use super::{valid_call_failure_code, CallFailure, CallFailureKind, MAX_CALL_FAILURE_CODE_BYTES};

#[test]
fn valid_call_failure_code_accepts_bounded_printable_ascii() {
    assert_eq!(valid_call_failure_code("XX000"), Some("XX000"));
    assert_eq!(valid_call_failure_code("23505"), Some("23505"));
    assert_eq!(
        valid_call_failure_code("game.invalid-input"),
        Some("game.invalid-input")
    );
    assert_eq!(
        valid_call_failure_code("db/conflict:1"),
        Some("db/conflict:1")
    );
    let max = "A".repeat(MAX_CALL_FAILURE_CODE_BYTES);
    assert_eq!(valid_call_failure_code(&max), Some(max.as_str()));
}

#[test]
fn valid_call_failure_code_rejects_empty_overlong_whitespace_control_and_non_ascii() {
    let overlong = "A".repeat(MAX_CALL_FAILURE_CODE_BYTES + 1);
    for bad in [
        "",
        " ",
        " XX000",
        "XX000 ",
        "XX 000",
        "XX\n000",
        "XX\r000",
        "XX\t000",
        "XX\0000",
        "XX\x7f000",
        "ERR_α",
        "[String length=500 truncated]",
        overlong.as_str(),
    ] {
        assert_eq!(
            valid_call_failure_code(bad),
            None,
            "expected reject: {bad:?}"
        );
    }
}

#[test]
fn call_failure_code_and_serde_preserve_valid_codes_and_fall_back_safely() {
    let plain = CallFailure::new(CallFailureKind::Unavailable, "plain failure");
    assert_eq!(plain.source_code, None);
    assert_eq!(plain.failure_code(), "error");
    let plain_json = serde_json::to_string(&plain).unwrap();
    assert!(!plain_json.contains("source_code"), "{plain_json}");
    let decoded_plain: CallFailure = serde_json::from_str(&plain_json).unwrap();
    assert_eq!(decoded_plain, plain);

    let coded = CallFailure::with_source_code(
        CallFailureKind::Unavailable,
        "db failure",
        Some("XX000".into()),
    );
    assert_eq!(coded.source_code.as_deref(), Some("XX000"));
    assert_eq!(coded.failure_code(), "XX000");
    let coded_json = serde_json::to_string(&coded).unwrap();
    let decoded_coded: CallFailure = serde_json::from_str(&coded_json).unwrap();
    assert_eq!(decoded_coded, coded);

    let rejected = CallFailure::with_source_code(
        CallFailureKind::Unavailable,
        "bad code",
        Some("bad\ncode".into()),
    );
    assert_eq!(rejected.source_code, None);
    assert_eq!(rejected.failure_code(), "error");

    // Even if constructed directly or deserialized from untrusted JSON, failure_code() re-validates.
    let untrusted = CallFailure {
        kind: CallFailureKind::Unavailable,
        message: "untrusted".into(),
        source_code: Some("has space".into()),
    };
    assert_eq!(untrusted.failure_code(), "error");
}
