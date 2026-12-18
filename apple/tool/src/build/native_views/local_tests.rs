use super::*;
use std::fs;

#[test]
fn ios_encodes_every_field_of_records_with_options() {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let dir = root.join("modules/meter");
    fs::create_dir_all(dir.join("ios")).unwrap();
    fs::write(dir.join("ios/Provider.swift"), "").unwrap();
    fs::write(root.join("app.json"), r#"{"packages":["local/meter"]}"#).unwrap();
    fs::write(
        dir.join("module.contract"),
        format!("{READING_TYPES}module:\n  async report() -> Report\n"),
    )
    .unwrap();
    let schema = local::load(root, "local/meter", Target::Ios).unwrap();
    let mut bindings = String::new();
    super::super::calls::adapter(&schema, "LocalMeter", "Meter", &mut bindings);
    for key in [
        "value", "id", "label", "flag", "reading", "samples", "values",
    ] {
        assert!(
            bindings.contains(&format!("encode(self.{key}, forKey: .{key})")),
            "{bindings}"
        );
    }
}

#[test]
fn selects_a_live_provider_and_emits_an_ordered_subscription() {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let dir = root.join("modules/first");
    fs::create_dir_all(dir.join("ios")).unwrap();
    fs::write(dir.join("ios/Provider.swift"), "").unwrap();
    fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"dev.exact.live","name":"Live"},"packages":["local/first"]}"#,
    )
    .unwrap();
    fs::write(
        dir.join("module.contract"),
        "module:\n  stream samples: string lossless(10)\n",
    )
    .unwrap();
    let entry = root.join("app.contract");
    fs::write(
        &entry,
        r#"use samples from "local/first"
component App:
  resource latest = samples() as shape string
  view:
    text latest
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let local = ios(&plan, root).unwrap();
    assert!(local.providers[0].bindings.contains("AsyncStream<String>"));
    assert!(local.calls);
}

#[test]
fn permission_requires_an_app_declared_purpose_for_the_selected_grant() {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let dir = root.join("modules/camera");
    fs::create_dir_all(dir.join("ios")).unwrap();
    fs::write(dir.join("ios/Provider.swift"), "").unwrap();
    fs::write(
        dir.join("module.contract"),
        "module:\n  requires media.camera\n  present scan() -> string\n",
    )
    .unwrap();
    let entry = root.join("app.contract");
    fs::write(
        &entry,
        r#"use scan from "local/camera"
component App:
  mutation answer as shape string
  action capture:
    send answer = scan()
  view:
    button "Scan" press=capture
"#,
    )
    .unwrap();
    let mut manifest = serde_json::json!({"app":{"name":"Scan","id":"test.scan"},"packages":["local/camera"],"grants":["media.camera"]});
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let refused = resolve(&plan, root, Target::Ios).err().unwrap();
    assert!(refused.contains("NSCameraUsageDescription"), "{refused}");
    manifest["apple"] =
        serde_json::json!({"permissions":{"NSCameraUsageDescription":"Scan item codes."}});
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    let package = resolve(&plan, root, Target::Ios).unwrap();
    assert_eq!(
        package.purposes["NSCameraUsageDescription"],
        "Scan item codes."
    );
    fs::write(
        dir.join("module.contract"),
        "module:\n  requires auth.redirect\n  present scan() -> string\n",
    )
    .unwrap();
    manifest["grants"] = serde_json::json!(["auth.redirect"]);
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let refused = resolve(&plan, root, Target::Ios).err().unwrap();
    assert!(refused.contains("urlSchemes"), "{refused}");
    manifest["host"] = serde_json::json!({"ios":{"urlSchemes":["appauth"]}});
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    let package = resolve(&plan, root, Target::Ios).unwrap();
    assert!(package.callbacks.contains("appauth") && package.purposes.is_empty());
    manifest["protocol_handlers"] = serde_json::json!([
        {"protocol":"sample","url":"/p/%s"},
        {"protocol":"appauth","url":"/unexpected/%s"}
    ]);
    fs::create_dir_all(dir.join("macos")).unwrap();
    fs::write(dir.join("macos/Provider.swift"), "").unwrap();
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    let ios = resolve(&plan, root, Target::Ios).unwrap();
    assert_eq!(ios.url_schemes(), ["sample", "appauth"]);
    assert!(!ios.routes.contains_key("appauth"));
    let fallback = resolve(&plan, root, Target::Macos).unwrap();
    assert_eq!(fallback.callbacks.len(), 2);
    assert!(fallback.routes.is_empty());
    manifest["host"]["macos"] = serde_json::json!({"urlSchemes":["appauth"]});
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    let mac = resolve(&plan, root, Target::Macos).unwrap();
    assert_eq!(mac.url_schemes(), ios.url_schemes());
    assert_eq!(mac.routes, ios.routes);
}

#[test]
fn only_reachable_providers_supply_views_on_the_selected_host() {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let mut plan = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    fs::write(root.join("app.json"), r#"{"app":{"id":"dev.exact.providers"},"packages":["local/first","local/other","local/unused"]}"#).unwrap();
    assert!(resolve(&plan, root, Target::Ios)
        .unwrap()
        .providers
        .is_empty());
    for slug in ["first", "other"] {
        let dir = root.join("modules").join(slug);
        let package = format!("local/{slug}");
        let tag = format!("local-s5-{slug}-map-view");
        plan.add_view(&tag, (&package, &package), false, &[], "");
        fs::create_dir_all(dir.join("ios")).unwrap();
        fs::write(
            dir.join("module.contract"),
            "module:\n  view map-view:\n    prop city: string\n",
        )
        .unwrap();
        fs::write(dir.join("ios/Provider.swift"), "").unwrap();
    }
    let providers = resolve(&plan, root, Target::Ios).unwrap();
    assert_eq!(providers.providers.len(), 2);
    assert!(providers.independent_providers());
    let sibling = root.join("modules/other/ios/Provider.swift");
    fs::write(&sibling, "import LocalFirst").unwrap();
    assert!(!providers.independent_providers());
    fs::remove_file(&sibling).unwrap();
    assert!(!providers.independent_providers());
    fs::write(sibling, "").unwrap();
    assert!(providers.providers[0].bindings.contains("FirstModule.self"));
    assert!(providers.providers[1].bindings.contains("OtherModule.self"));
    assert!(resolve(&plan, root, Target::Macos).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            root.join("app.json"),
            root.join("modules/first/ios/Other.swift"),
        )
        .unwrap();
        assert!(resolve(&plan, root, Target::Ios).is_err());
    }
}
