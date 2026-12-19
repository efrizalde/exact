use super::*;

#[test]
fn delivery_bootstrap_selects_per_app_link() {
    let app = TempDir::new().unwrap();
    write_hello_app(
        app.path(),
        serde_json::json!({"app":{"id":"com.exact.hello","name":"Hello"}}),
    );
    let manifest = HostPackManifest::default_for(SdkTarget::Device);
    let request = ClassifyRequest {
        app_dir: app.path(),
        overrides: Default::default(),
        sdk: SdkTarget::Device,
        host_target: Target::LinuxX64,
        host_env: HostEnvironment::default(),
        development_host: Some(DevelopmentHost {
            manifest: &manifest,
            part_pin: None,
        }),
    };
    assert!(classify(&request).unwrap().stampable);
    fs::write(app.path().join("delivery.json"), b"{}").unwrap();
    let classified = classify(&request).unwrap();
    assert!(!classified.stampable);
    assert!(classified
        .native_reasons
        .iter()
        .any(|r| r.kind == "ota_store_requires_native_binary"));

    fs::remove_file(app.path().join("delivery.json")).unwrap();
    fs::write(
        app.path().join("app.contract"),
        "component App:\n  action check:\n    deliveryCheck()\n  view:\n    button \"Check\" press=check\n",
    ).unwrap();
    let unlinked = classify(&request).unwrap();
    assert!(!unlinked.stampable);
    assert!(unlinked
        .native_reasons
        .iter()
        .any(|r| r.kind == "delivery_check_unlinked"));
}
