use exact_macos::{admit_plan, build::emit_links, select::select_for_plan, MacosAppConfig};
use std::{fs, path::Path};

fn panel(app: &Path) -> exact_plan::Plan {
    fs::write(
        app.join("app.json"),
        r#"{"name":"Panel","app":{"id":"test.native.panel","name":"Panel"},"modules":["sample-panel","later-panel"]}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        include_str!("package/Panel.contract"),
    )
    .unwrap();
    exact_macos::build::compile_app_plan(app).unwrap().0
}

#[test]
fn seeded_macos_native_view_requires_swift_and_selects_only_its_own_host() {
    let root = tempfile::tempdir().unwrap();
    let app = root.path();
    let plan = panel(app);
    let plain = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    let missing = admit_plan(&plan, app, false).unwrap_err();
    assert!(
        missing
            .iter()
            .any(|r| r.message.contains("modules/apple/*.swift")),
        "{missing:?}"
    );
    let modules = app.join("modules/apple");
    fs::create_dir_all(&modules).unwrap();
    let source = modules.join("Panel.swift");
    #[cfg(unix)]
    {
        fs::write(app.join("outside.swift"), "").unwrap();
        std::os::unix::fs::symlink("../../outside.swift", &source).unwrap();
        let invalid = admit_plan(&plan, app, false).unwrap_err();
        assert!(
            invalid
                .iter()
                .any(|r| r.message.contains("escapes modules/apple")),
            "{invalid:?}"
        );
        fs::remove_file(&source).unwrap();
        let cycle = modules.join("again");
        std::os::unix::fs::symlink(".", &cycle).unwrap();
        let invalid = admit_plan(&plan, app, false).unwrap_err();
        assert!(
            invalid.iter().any(|r| r.message.contains("cycle")),
            "{invalid:?}"
        );
        admit_plan(&plain, app, false).unwrap();
        fs::remove_file(cycle).unwrap();
    }
    let launch = modules.join("apple/launch");
    fs::create_dir_all(&launch).unwrap();
    fs::write(launch.join("AppleLaunch.swift"), "import AppKit").unwrap();
    assert!(admit_plan(&plan, app, false).is_err());
    fs::write(&source, include_str!("NativePanel.swift")).unwrap();
    assert_eq!(
        exact_apple_tool::build::native_views::discover_swift_sources(app).unwrap(),
        [source.canonicalize().unwrap()]
    );
    admit_plan(&plan, app, false).unwrap();
    // Registration is generated separately from the host's scene hooks.
    let out = tempfile::tempdir().unwrap();
    let build = exact_apple_tool::build::native_views::local::Build {
        out: out.path(),
        cache: out.path(),
        resources: out.path(),
        sdk: "",
        sdk_name: "macosx",
        triple: "arm64-apple-macos14.0",
        has_exact_modules: false,
    };
    let mut sources = Vec::new();
    exact_apple_tool::build::native_views::local::macos(&plan, app)
        .unwrap()
        .attach(&build, &mut sources)
        .unwrap();
    assert!(sources.contains(&source.canonicalize().unwrap()));
    assert!(fs::read_to_string(out.path().join("AppModules.swift"))
        .unwrap()
        .contains("exactModule"));
    let cfg = MacosAppConfig::load(app).unwrap();
    for release in [false, true] {
        let selected = select_for_plan(&plan, &cfg, release);
        assert!(selected.native_hints && selected.captured.is_some_and(|c| c.shown));
        let (_, swift) = emit_links(&selected);
        assert!(swift.contains("SceneNativeViewContainer"));
        let (_, plain_swift) = emit_links(&select_for_plan(&plain, &cfg, release));
        assert!(!plain_swift.contains("exactModule") && !plain_swift.contains("NativeViewHost"));
    }
}

#[test]
fn seeded_launch_requires_declared_local_sources_and_preserves_order() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    let plan = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    let check = |names: &str| {
        fs::write(app.join("app.json"), format!(r#"{{"launch":{names}}}"#)).unwrap();
        admit_plan(&plan, app, false)
    };
    for names in [
        r#"["first","first"]"#,
        r#"["../path"]"#,
        r#"[""]"#,
        r#"["A"]"#,
        r#"["2a"]"#,
        r#"["x-y"]"#,
        "null",
    ] {
        assert!(check(names).is_err(), "{names}");
    }
    let both = r#"["timer","cache2"]"#;
    let timer = app.join("modules/timer/apple/launch");
    let cache = app.join("modules/cache2/apple/launch");
    fs::create_dir_all(&timer).unwrap();
    fs::write(timer.join("Timer.swift"), "").unwrap();
    assert!(check(both).unwrap_err()[0]
        .message
        .contains("modules/cache2/apple/launch"));
    #[cfg(unix)]
    {
        fs::create_dir_all(cache.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&timer, &cache).unwrap();
        assert!(check(both).is_err());
        fs::remove_file(&cache).unwrap();
        fs::create_dir(&cache).unwrap();
        let alias = cache.join("Alias.swift");
        std::os::unix::fs::symlink(timer.join("Timer.swift"), &alias).unwrap();
        assert!(check(both).is_err());
        fs::remove_file(alias).unwrap();
    }
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("Cache.swift"), "").unwrap();
    check(both).unwrap();
    let links = || {
        let config = MacosAppConfig::load(app).unwrap();
        emit_links(&select_for_plan(&plan, &config, true)).1
    };
    let active = links();
    assert!(active.find("TimerLaunch.self").unwrap() < active.find("Cache2Launch.self").unwrap());
    check("[]").unwrap();
    let plain = links();
    assert!(!plain.contains("ExactLaunchPart"));
    assert!(!plain.contains("ExactSceneCovered"));
}

#[test]
fn origin_does_not_link_the_core_text_scale_entry() {
    let plan = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    let config = MacosAppConfig::defaults_for("demo");
    let mut selected = select_for_plan(&plan, &config, false);
    assert!(emit_links(&selected).0.contains("exact_mac_text_scale"));
    selected.origin = true;
    selected.captured = None;
    assert!(!emit_links(&selected).0.contains("text_scale"));
}
