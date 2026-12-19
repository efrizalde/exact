use super::*;

fn plan(properties: &str) -> exact_plan::Plan {
    contract::compile(&format!(
        "component App\n  state on = true\n  view\n    column {properties}\n      text \"a\"\n"
    ))
    .unwrap()
}

fn check_archives(app: &exact_plan::Plan, orientation: bool, wake: bool) {
    let mut own = Selected::of(&BuildAction::LinkOwn(Own::Core));
    own.select_app_providers(app, &serde_json::Value::Null, true)
        .unwrap();
    for (catalogue, piece, needs_std) in [
        ("rust", "session", false),
        ("rust-native", "inputs", false),
        ("rust-native", "session", true),
    ] {
        let plan = own.ios_plan(false, (catalogue, "aarch64-apple-ios", piece), needs_std);
        assert_eq!(
            core_archive_recipe("out", &plan, None).is_err(),
            orientation || wake
        );
        let args = core_archive_recipe("out", &plan, Some("links.rs")).unwrap();
        assert_eq!(
            args.iter().any(|arg| arg.contains("exact_orientationlock")),
            orientation
        );
        assert_eq!(args.iter().any(|arg| arg.contains("exact_wakelock")), wake);
    }
}

#[test]
fn orientationlock_links_its_record_and_reader_independently_of_wake() {
    let hello = contract::compile_path(&crate::root().join("apps/hello/app.contract")).unwrap();
    for (app, orientation, wake) in [
        (hello, false, false),
        (plan(r#"wakelock="screen""#), false, true),
        (plan(r#"orientationlock="none""#), true, false),
        (plan(r#"orientationlock="current""#), true, false),
        (
            plan(r#"orientationlock=(on ? "current" : "none")"#),
            true,
            false,
        ),
        (
            plan(r#"wakelock="screen" orientationlock="landscape""#),
            true,
            true,
        ),
    ] {
        check_archives(&app, orientation, wake);
        let mut selected = Selected::of(&BuildAction::Link);
        selected
            .select_app_providers(&app, &serde_json::Value::Null, true)
            .unwrap();
        assert_eq!(selected.orientationlock, orientation);
        assert_eq!(selected.wakelock, wake);
        if orientation {
            assert!(selected.is_core());
        }
        for prefix in ["exact_session_", "exact_clock_shown_"] {
            let (mut header, mut registry, mut sources) =
                (String::new(), String::new(), Vec::new());
            selected
                .link_screen_requests(prefix, &mut header, &mut registry, &mut sources)
                .unwrap();
            assert_eq!(
                header.contains(&format!("bool {prefix}orientationlock(")),
                orientation
            );
            assert_eq!(
                registry.contains(&format!("let observeOrientation = {prefix}orientationlock")),
                orientation
            );
            assert_eq!(
                sources.iter().any(|p| p.ends_with("OrientationLock.swift")),
                orientation
            );
            assert_eq!(
                sources
                    .iter()
                    .any(|p| p.ends_with("OrientationPolicy.swift")),
                orientation
            );
            assert_eq!(sources.iter().any(|p| p.ends_with("Wakelock.swift")), wake);
            for (hook, wake_call, lock_call) in [
                (
                    "updateScreenWindow",
                    "updateWakelockWindow",
                    "syncOrientationLock",
                ),
                ("syncScreenRequests", "syncWakelock", "syncOrientationLock"),
                (
                    "closeScreenRequests",
                    "closeWakelock",
                    "closeOrientationLock",
                ),
            ] {
                let signature = format!("func {hook}(_ view: SessionView) {{");
                let body = registry
                    .split_once(&signature)
                    .map(|(_, rest)| rest.split_once('}').unwrap().0);
                assert_eq!(body.is_some(), wake || orientation, "{hook}");
                if let Some(body) = body {
                    assert_eq!(body.contains(&format!("{wake_call}(view)")), wake, "{hook}");
                    assert_eq!(
                        body.contains(&format!("{lock_call}(view)")),
                        orientation,
                        "{hook}"
                    );
                }
            }
            if !orientation && !wake {
                assert!(header.is_empty() && registry.is_empty() && sources.is_empty());
            }
        }
        let worker = selected.link_screen_requests(
            "exact_worker_",
            &mut String::new(),
            &mut String::new(),
            &mut Vec::new(),
        );
        assert_eq!(worker.is_err(), orientation || wake);
    }
}

#[test]
fn check_and_build_refuse_orientationlock_without_a_standalone_reader() {
    let app = plan(r#"orientationlock="portrait""#);
    for (kind, standalone) in [
        (None, false),
        (Some(Own::Seed), true),
        (Some(Own::DynamicCore), true),
    ] {
        let mut product = Selected::of(&kind.map_or(BuildAction::Link, BuildAction::LinkOwn));
        let error = product
            .select_app_providers(&app, &serde_json::Value::Null, standalone)
            .unwrap_err();
        assert!(error.contains("orientationlock"), "{error}");
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let manifest = root.join("app.json");
    let plain = r#"{"app":{"id":"dev.exact.orientation","name":"Directions"}}"#;
    fs::write(&manifest, plain).unwrap();
    let refused = |app, origin| {
        crate::admit::check_ios_plan(app, root, origin, true)
            .err()
            .unwrap_or_default()
            .iter()
            .any(|r| r.key.as_deref() == Some("prop.orientationlock"))
    };
    assert!(crate::admit::check_ios_plan(&app, root, false, true).is_ok());
    assert!(refused(&app, true));
    fs::write(
        root.join("app.contract"),
        "component App\n  view\n    column orientationlock=\"portrait\"\n      text \"a\"\n",
    )
    .unwrap();
    let error = crate::build::resident::Resident::preflight("orientation", root).unwrap_err();
    assert!(error.to_string().contains("orientationlock"), "{error}");
    fs::write(&manifest, r#"{"app":{"id":"dev.exact.orientation","name":"Directions"},"worlds":{"world":"exact-game-vector-swarm"}}"#).unwrap();
    assert!(refused(&app, false));
    fs::write(&manifest, plain).unwrap();
    fs::create_dir(root.join("data")).unwrap();
    fs::write(root.join("data/Cargo.toml"), "").unwrap();
    let canvas =
        contract::compile("component App\n  view\n    canvas orientationlock=\"current\"\n")
            .unwrap();
    assert!(refused(&canvas, false));
}
