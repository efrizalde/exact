use super::*;

#[test]
fn only_an_accepted_submission_with_an_id_can_be_stapled() {
    accepted(br#"{"status":"Accepted","id":"ticket"}"#).unwrap();
    for reply in [
        r#"{"status":"Invalid","id":"ticket"}"#,
        r#"{"status":"In Progress","id":"ticket"}"#,
        r#"{"status":"Accepted","id":""}"#,
        r#"{"status":"Accepted"}"#,
        "invalid JSON",
    ] {
        assert!(accepted(reply.as_bytes()).is_err(), "{reply}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn stalled_image_process_is_reaped() {
    let dir = tempfile::tempdir().unwrap();
    let result = run_disk_image(
        Command::new("/bin/sleep").arg("60"),
        dir.path(),
        Duration::ZERO,
    );
    assert!(result.unwrap_err().contains("timed out"));
}
