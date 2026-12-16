//! A development host maps `protocol_handlers` from the bundle as a linked app maps its own.
use super::*;

fn packages(resident: bool) -> Packages {
    let mut packages = Packages::default();
    packages.routes = BTreeMap::from([("sample".into(), "/p?url=%s".into())]);
    packages.resident = resident;
    packages
}

#[test]
fn a_development_host_reads_its_routes_from_the_bundle() {
    let linked = packages(false).route_source(false, None).unwrap();
    assert!(
        linked.contains(r#"case "sample": template = "/p?url=%s""#),
        "{linked}"
    );
    assert!(!linked.contains("ExactProtocolRoutes"), "{linked}");
    // The prebuilt host is compiled once for every app: the app's own routes never reach it.
    let resident = packages(true).route_source(false, None).unwrap();
    assert!(!resident.contains("sample"), "{resident}");
    assert!(resident.contains(r#"forInfoDictionaryKey: "ExactProtocolRoutes""#));
    assert_eq!(resident.matches("func sceneLocation(").count(), 1);
    assert!(resident.contains(RESIDENT_GUARD) && resident.contains(ENCODE));
    let mut empty = Packages::default();
    empty.resident = true;
    assert_eq!(empty.route_source(false, None), Some(resident));
    // An app without handlers keeps the host's own scene location; AppKit is unchanged.
    assert_eq!(Packages::default().route_source(false, None), None);
    assert_eq!(packages(true).route_source(true, None).unwrap(), {
        let mut mac = mapper(&packages(true).routes, &BTreeSet::new(), false);
        mac.push_str(MAC);
        mac
    });
}

#[cfg(target_os = "macos")]
#[test]
fn the_bundle_table_encodes_a_link_as_the_linked_mapper_does() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("Resident.swift");
    let mut code = packages(true).route_source(false, None).unwrap();
    code.push_str(
        r#"final class ScreenController { var sessions: [Int] = [] }
let routes = ["sample": "/p?url=%s"]
precondition(tableProtocolRoute("sample://p/abc", recipients:1, routes) == "/p?url=sample%3A%2F%2Fp%2Fabc")
precondition(tableProtocolRoute("Sample://p/a%20b?q=x&y=1#tail", recipients:1, routes) == "/p?url=Sample%3A%2F%2Fp%2Fa%2520b%3Fq%3Dx%26y%3D1%23tail")
precondition(tableProtocolRoute("sample://p/!*'()", recipients:1, routes) == "/p?url=sample%3A%2F%2Fp%2F!*'()")
precondition(tableProtocolRoute("sample://p/abc", recipients:2, routes) == nil)
precondition(tableProtocolRoute("sample://p/abc", recipients:0, routes) == nil)
precondition(tableProtocolRoute("/local", recipients:1, routes) == "/local")
precondition(tableProtocolRoute("exact3:///path", recipients:1, routes) == "exact3:///path")
precondition(tableProtocolRoute("other://x", recipients:1, routes) == "other://x")
// A script has no ExactProtocolRoutes, so it opens every URL as the host did before.
precondition(appProtocolRoutes.isEmpty)
MainActor.assumeIsolated {
  precondition(sceneLocation(ScreenController(), "sample://p/abc", 2) == "sample://p/abc")
}
"#,
    );
    std::fs::write(&source, code).unwrap();
    crate::run("xcrun", &["swift".to_owned(), source.display().to_string()]).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn only_one_recipient_gets_the_encoded_link_and_sdk_callbacks_stay_private() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("Launch.swift");
    let mut code = mapper(
        &BTreeMap::from([
            ("sample".into(), "/p?url=%s".into()),
            ("appauth".into(), "/auth/%s".into()),
        ]),
        &BTreeSet::from(["appauth".into()]),
        false,
    );
    code.push_str(r#"
precondition(appProtocolRoute("sample://p/abc", recipients:1) == "/p?url=sample%3A%2F%2Fp%2Fabc")
precondition(appProtocolRoute("Sample://p/a%20b?q=x&y=1#tail", recipients:1) == "/p?url=Sample%3A%2F%2Fp%2Fa%2520b%3Fq%3Dx%26y%3D1%23tail")
precondition(appProtocolRoute("sample://p/!*'()", recipients:1) == "/p?url=sample%3A%2F%2Fp%2F!*'()")
precondition(appProtocolRoute("sample://p/abc", recipients:2) == nil)
precondition(appProtocolRoute("sample://p/abc", recipients:0) == nil)
precondition(appProtocolRoute("APPAUTH://ok", recipients:1) == nil)
precondition(appProtocolRoute("/local", recipients:1) == "/local")
precondition(appProtocolRoute("exact3:///path", recipients:1) == "exact3:///path")
"#);
    std::fs::write(&source, code).unwrap();
    crate::run("xcrun", &["swift".to_owned(), source.display().to_string()]).unwrap();
}
