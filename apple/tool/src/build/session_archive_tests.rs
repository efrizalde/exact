use super::SessionArchive;

#[test]
fn a_select_alone_needs_intrinsic_sizing_without_a_javascript_carrier() {
    let text = contract::compile("component App:\n  view:\n    text \"Dark\"\n").unwrap();
    assert!(SessionArchive::for_plan(&text, false).is_none());
    let menu = contract::compile(
        "component App:\n  view:\n    select value=\"dark\" aria-label=\"Theme\":\n      option \"Dark\" value=\"dark\"\n",
    ).unwrap();
    for carrier in [false, true] {
        let archive = SessionArchive::for_plan(&menu, carrier).unwrap();
        assert!(archive.select_control);
        assert_eq!(archive.ibex_carrier, carrier);
        assert!(!archive.gestures);
    }
}

#[test]
fn selected_archive_keeps_other_session_features_and_isolates_the_cache() {
    for simulator in [false, true] {
        for args in crate::build::archive_recipes(simulator) {
            assert!(!args.iter().any(|arg| arg.contains("exact_key_routes")));
            assert!(!args.iter().any(|arg| arg.contains("exact_select_control")));
            assert!(!args.iter().any(|arg| arg.contains("exact_wall_clock")));
        }
    }
    let mut directories = std::collections::BTreeSet::new();
    for mask in 1..64 {
        let selected = SessionArchive {
            markdown_runs: mask & 32 != 0,
            gestures: mask & 1 != 0,
            ibex_carrier: mask & 2 != 0,
            select_control: mask & 4 != 0,
            key_routes: mask & 16 != 0,
            wall_clock: mask & 8 != 0,
        };
        let (_, _, args) = selected.recipe(
            "aarch64-apple-ios-sim",
            "rust-vectors-admission-images",
            "session",
        );
        let value = |key| args.windows(2).find(|p| p[0] == key).map(|p| p[1].as_str());
        assert!(directories.insert(value("--target-dir").unwrap().to_owned()));
        let features = value("--features").unwrap_or("");
        assert_eq!(
            value("--features").is_some(),
            selected.gestures || selected.ibex_carrier
        );
        assert_eq!(features.contains("gestures"), selected.gestures);
        assert_eq!(features.contains("ibex-carrier"), selected.ibex_carrier);
        let flags = args
            .iter()
            .find(|arg| arg.starts_with("build.rustflags="))
            .unwrap();
        for flag in [
            "exact_vectors",
            "exact_typography",
            "exact_native",
            "exact_scene_admission",
            "exact_vector_images",
        ] {
            assert!(flags.contains(flag), "{flags}");
        }
        assert_eq!(
            flags.contains("exact_markdown_runs"),
            selected.markdown_runs
        );
        assert_eq!(flags.contains("exact_key_routes"), selected.key_routes);
        assert_eq!(flags.contains("exact_wall_clock"), selected.wall_clock);
        assert_eq!(
            flags.contains("exact_select_control"),
            selected.select_control
        );
    }
}

#[test]
fn ibex_features_reach_the_session_through_each_package() {
    let (pkg, lib, args) = SessionArchive {
        ibex_carrier: true,
        ..Default::default()
    }
    .recipe("aarch64-apple-ios-sim", "rust-native", "session");
    assert_eq!(pkg, "exact-apple-session");
    assert_eq!(lib, "exact_apple_session");
    assert!(args
        .windows(2)
        .any(|w| w[0] == "--features" && w[1] == "ibex-carrier"));
    assert!(args
        .windows(2)
        .any(|w| w[0] == "--target-dir" && w[1] == "target/skelios/rust-native-ibex"));

    let (pkg_in, lib_in, args_both) = SessionArchive {
        gestures: true,
        ibex_carrier: true,
        ..Default::default()
    }
    .recipe("aarch64-apple-ios-sim", "rust-native", "inputs");
    assert_eq!(pkg_in, "exact-apple-inputs");
    assert_eq!(lib_in, "exact_apple_inputs");
    assert!(args_both.windows(2).any(|w| w[0] == "--features"
        && w[1] == "exact-apple-session/gestures,exact-apple-session/ibex-carrier"));
    assert!(args_both
        .windows(2)
        .any(|w| w[0] == "--target-dir" && w[1] == "target/skelios/rust-native-gestures-ibex"));

    // The image reports package forwards both features through the images package.
    let (pkg_ir, lib_ir, args_ir) = SessionArchive {
        gestures: true,
        ibex_carrier: true,
        ..Default::default()
    }
    .recipe("aarch64-apple-ios-sim", "rust-native", "image_reports");
    assert_eq!(pkg_ir, "exact-apple-image-reports");
    assert_eq!(lib_ir, "exact_apple_image_reports");
    assert!(args_ir
        .windows(2)
        .any(|w| w[0] == "--features" && w[1] == "gestures,ibex-carrier"));
}

#[test]
fn resident_select_sizing_tracks_the_uikit_host() {
    use crate::build::prebuilt::{Recipe, ResidentKind};
    for kind in [
        ResidentKind::Core,
        ResidentKind::Calls,
        ResidentKind::Canvas,
        ResidentKind::CanvasCalls,
    ] {
        let recipe = Recipe::new(kind);
        for measure in [false, true] {
            let flags = recipe.rust_flags(measure, true);
            assert!(flags.contains("exact_markdown_runs"));
            assert_eq!(flags.contains("'exact_app_calls'"), kind.calls());
            assert_eq!(
                flags.contains("'exact_canvas_measure'"),
                measure && kind.draws()
            );
            assert_eq!(
                flags.contains("'exact_select_control'"),
                !kind.draws(),
                "resident select sizing must match the host: {flags}"
            );
        }
    }
}

#[test]
fn markdown_labels_select_native_run_records_and_the_reader() {
    for (markup, expected) in [
        (r#"markup="markdown""#, true),
        (r#"markup=(formatted ? "markdown" : "none")"#, true),
        (r#"markup="none""#, false),
        ("", false),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state formatted = true\n  view:\n    text \"**bold**\" {markup}\n"
        ))
        .unwrap();
        let archive = SessionArchive::for_plan(&plan, false);
        assert_eq!(archive.is_some(), expected, "{markup}");
        assert_eq!(crate::selection::native_hints(&plan), expected, "{markup}");
        for reloadable in [false, true] {
            let mut sources = Vec::new();
            crate::build::swift_link::text_sources(&mut sources, true, true, &plan, reloadable);
            for file in ["MarkdownWire.swift", "MarkdownText.swift"] {
                assert_eq!(
                    sources.iter().any(|p| p.ends_with(file)),
                    expected || reloadable,
                    "{file} with {markup}"
                );
            }
        }
        if let Some(archive) = archive {
            let (_, _, args) = archive.recipe("aarch64-apple-ios", "rust-native", "session");
            assert!(args.iter().any(|arg| arg.contains("exact_markdown_runs")));
        }
    }
}
