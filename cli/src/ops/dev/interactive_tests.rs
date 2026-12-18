use super::*;

#[test]
fn only_interactive_ios_refuses_an_http_source() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let app = dir.join("app.contract");
    fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"org.example.weather","name":"Weather"}}"#,
    )
    .unwrap();
    fs::write(
        &app,
        r#"type Current = {
  temperature: number,
}
source weather() -> Current:
  url "https://example.org/current"
component App:
  resource now = weather() as shape Current
  view:
    text (pending(now) ? "pending" : "ready")
"#,
    )
    .unwrap();

    // A socket client can still answer the same request in a deterministic session.
    assert!(Resident::preflight(DEV_SESSION, dir).unwrap().is_none());
    let error = preflight_interactive_ios(dir).unwrap_err();
    assert!(error.contains("HTTP source `weather`"), "{error}");
    assert!(
        error.contains("exact-apple-tool build simulator"),
        "{error}"
    );
    assert!(!error.contains("example.org"), "{error}");

    fs::write(app, "component App:\n  view:\n    text \"Ready\"").unwrap();
    preflight_interactive_ios(dir).unwrap();
}
