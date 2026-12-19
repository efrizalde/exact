use super::*;

pub(super) fn run_all() {
    route_fixture_is_admitted_on_ios();
    pixel_verifier_accepts_clean_and_refuses_leaks();
    png_decoder_and_content_crop();
    seed_patch_registered_and_applies();
    unavailable_env_error_classification();
}

#[test]
fn route_fixture_is_admitted_on_ios() {
    let plan = contract::compile(PAINT_PROBE_APP).unwrap();
    assert_eq!(plan.routes.iter().filter(|r| r.tab).count(), 2);
    assert!(exact_apple_tool::selection::navigation_chrome(&plan));
    exact_apple_tool::admit_ios_plan(&plan, &root().join("apps/hello"), false).unwrap();
}

#[test]
fn unavailable_env_error_classification() {
    assert!(is_unavailable_env_error(
        &Failure::environment(
            "cannot start simctl list devicetypes runtimes -j: No such file or directory (os error 2); check Xcode"
        ),
        false,
    ));
    assert!(is_unavailable_env_error(
        &Failure::environment("cannot start xcrun --find simctl: No such file or directory"),
        false,
    ));
    assert!(!is_unavailable_env_error(
        &Failure::environment(
            "cannot start simctl list devicetypes runtimes -j: Exec format error (os error 8); check Xcode"
        ),
        false,
    ));
    assert!(!is_unavailable_env_error(
        &Failure::environment(
            "cannot start simctl list devicetypes runtimes -j: Bad CPU type in executable; check Xcode"
        ),
        false,
    ));
    assert!(!is_unavailable_env_error(
        &Failure::environment(
            "cannot start simctl list devicetypes runtimes -j: Permission denied (os error 13); check Xcode"
        ),
        false,
    ));
    assert!(is_unavailable_env_error(
        &Failure::environment(
            "missing Xcode tool simctl: xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH"
        ),
        false,
    ));
    assert!(is_unavailable_env_error(
        &Failure::environment(
            "simulator requires com.apple.CoreSimulator.SimRuntime.iOS-26-5; install it"
        ),
        false,
    ));
    assert!(is_missing_xcrun_tool(
        "simctl",
        "xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH",
        ""
    ));
    assert!(is_missing_xcrun_tool(
        "xcodebuild",
        "xcrun: error: invalid active developer path (/Library/Developer/CommandLineTools)",
        ""
    ));
    assert!(is_missing_xcrun_tool(
        "xcodebuild",
        "xcode-select: error: no developer tools were found, requesting install.\nChoose an option in the dialog to download the command line developer tools.\nSee `man xcode-select` for more details.",
        ""
    ));
    assert!(!is_missing_xcrun_tool(
        "simctl",
        "xcrun: error: unable to find utility \"simctl\": incompatible architecture (have x86_64, need arm64)",
        ""
    ));
    assert!(!is_missing_xcrun_tool(
        "simctl",
        "xcrun: error: unable to find utility \"simctl\": unexpected suffix",
        ""
    ));
    assert!(!is_missing_xcrun_tool(
        "simctl",
        "xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH",
        " "
    ));
    assert!(!is_missing_xcrun_tool(
        "simctl",
        "xcrun: error: unable to find utility \"simctl\"\nInput/output error",
        ""
    ));
    assert!(!is_missing_xcrun_tool(
        "simctl",
        "i/o error: unable to find utility \"simctl\"",
        ""
    ));
    assert!(!is_missing_xcrun_tool(
        "simctl",
        "xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH",
        "/usr/bin/simctl"
    ));
    assert!(!is_missing_xcrun_tool(
        "simctl",
        "Agreeing to the Xcode/iOS license requires admin privileges, please run sudo xcodebuild -license",
        ""
    ));
    assert!(!is_unavailable_env_error(
        &Failure::environment(
            "missing Xcode tool simctl: Agreeing to the Xcode/iOS license requires admin privileges"
        ),
        false,
    ));
    assert!(!is_unavailable_env_error(
        &Failure::environment("simctl bootstatus test -b exceeded its 240s deadline"),
        false,
    ));
    assert!(!is_unavailable_env_error(
        &Failure::environment("test simulator bad-id must be a booted device"),
        true,
    ));
    assert!(!is_unavailable_env_error(
        &Failure::environment("simulator requires iOS-26-5"),
        true,
    ));
    assert!(!is_unavailable_env_error(
        &Failure::Internal("simctl failed".into()),
        false,
    ));

    let pin = simulator::pin();
    let devices = json!([{"identifier": pin.device_type}]);
    let inventory = json!({
        "runtimes": [{
            "identifier": pin.runtime,
            "isAvailable": true,
            "version": "26.5",
            "buildversion": "23F77",
            "supportedDeviceTypes": devices
        }],
        "devicetypes": devices
    });
    let hard_error = |text: &str| {
        let error = pin.validate(text).unwrap_err();
        assert!(matches!(error, Failure::Internal(_)), "{error:?}");
        assert!(!is_unavailable_env_error(&error, false), "{error:?}");
        error.to_string()
    };
    for detail in ["Input/output error", "Bad CPU type in executable"] {
        let mut broken = inventory.clone();
        broken["runtimes"][0]["isAvailable"] = false.into();
        broken["runtimes"][0]["availabilityError"] = detail.into();
        assert!(hard_error(&broken.to_string()).contains(detail));
    }
    for key in [
        "isAvailable",
        "supportedDeviceTypes",
        "version",
        "buildversion",
    ] {
        let mut missing = inventory.clone();
        missing["runtimes"][0].as_object_mut().unwrap().remove(key);
        assert!(hard_error(&missing.to_string()).contains(key));
    }
    for bad in [json!({"bad":true}), json!("malformed"), json!([{}])] {
        let mut malformed = inventory.clone();
        malformed["runtimes"][0]["supportedDeviceTypes"] = bad.clone();
        hard_error(&malformed.to_string());
        malformed["devicetypes"] = bad;
        malformed["runtimes"] = json!([]);
        hard_error(&malformed.to_string());
    }
    let duplicate = inventory.to_string().replace(
        r#""isAvailable":true"#,
        r#""isAvailab\u006ce":false,"isAvailable":true"#,
    );
    assert!(hard_error(&duplicate).contains("duplicate JSON object key"));

    for key in ["runtimes", "devicetypes"] {
        let mut absent = inventory.clone();
        absent[key] = json!([]);
        let error = pin.validate(&absent.to_string()).unwrap_err();
        assert!(is_unavailable_env_error(&error, false), "{error:?}");
    }
}

#[test]
fn pixel_verifier_accepts_clean_and_refuses_leaks() {
    // Exhaustively verify all 16,777,216 RGB triples match at most one predicate.
    for r in 0u8..=255 {
        for g in 0u8..=255 {
            for b in 0u8..=255 {
                let hits = usize::from(is_red_beacon(r, g, b))
                    + usize::from(is_blue_banner(r, g, b))
                    + usize::from(is_teal_banner(r, g, b))
                    + usize::from(is_green_marker(r, g, b))
                    + usize::from(is_purple_marker(r, g, b))
                    + usize::from(is_amber_marker(r, g, b));
                assert!(
                    hits <= 1,
                    "probe color predicates overlapped on RGB({r}, {g}, {b})"
                );
            }
        }
    }

    // Verify all 6 nominal probe colors match their own bucket and neutral UI colors match none.
    let samples: [([u8; 3], FrameCounts); 9] = [
        (
            [0xdc, 0x26, 0x26],
            FrameCounts {
                red_beacon: 1,
                ..Default::default()
            },
        ),
        (
            [0x1d, 0x4e, 0xd8],
            FrameCounts {
                blue_banner: 1,
                ..Default::default()
            },
        ),
        (
            [0x0d, 0x94, 0x88],
            FrameCounts {
                teal_banner: 1,
                ..Default::default()
            },
        ),
        (
            [0x16, 0xa3, 0x4a],
            FrameCounts {
                green_marker: 1,
                ..Default::default()
            },
        ),
        (
            [0x93, 0x33, 0xea],
            FrameCounts {
                purple_marker: 1,
                ..Default::default()
            },
        ),
        (
            [0xd9, 0x77, 0x06],
            FrameCounts {
                amber_marker: 1,
                ..Default::default()
            },
        ),
        ([0xf8, 0xfa, 0xfc], FrameCounts::default()),
        ([0x33, 0x41, 0x55], FrameCounts::default()),
        ([0x0f, 0x17, 0x2a], FrameCounts::default()),
    ];
    for (rgb, expected) in samples {
        assert_eq!(
            count_frame_pixels(&rgb, 1, 1, 3, 1, None),
            expected,
            "{rgb:?}"
        );
    }

    // Semi-transparent RGBA pixels (alpha < 255) must be ignored.
    let translucent = [0xdc, 0x26, 0x26, 200, 0xdc, 0x26, 0x26, 255];
    assert_eq!(
        count_frame_pixels(&translucent, 2, 1, 4, 1, None),
        FrameCounts {
            red_beacon: 1,
            ..Default::default()
        }
    );

    let clean_home = FrameCounts {
        red_beacon: 25_000,
        green_marker: 4_000,
        ..Default::default()
    };
    let clean_detail = FrameCounts {
        blue_banner: 20_000,
        purple_marker: 4_000,
        ..Default::default()
    };
    let clean_other = FrameCounts {
        teal_banner: 20_000,
        amber_marker: 4_000,
        ..Default::default()
    };
    verify_route_pixels(ExpectedRoute::Home, clean_home, "clean home").unwrap();
    verify_route_pixels(ExpectedRoute::Detail, clean_detail, "clean detail").unwrap();
    verify_route_pixels(ExpectedRoute::Other, clean_other, "clean other").unwrap();

    for (route, confirmed_counts) in [
        (
            ExpectedRoute::Home,
            FrameCounts {
                teal_banner: MIN_BANNER_PIXELS,
                ..clean_home
            },
        ),
        (
            ExpectedRoute::Detail,
            FrameCounts {
                red_beacon: MIN_BEACON_PIXELS,
                ..clean_detail
            },
        ),
        (
            ExpectedRoute::Other,
            FrameCounts {
                red_beacon: MIN_BEACON_PIXELS,
                ..clean_other
            },
        ),
    ] {
        let frame = WalkFrame {
            url: route.url().into(),
            first_counts: confirmed_counts,
            confirmed_counts,
            shot_path: PathBuf::new(),
            confirm_path: PathBuf::new(),
            heading_shown: true,
            leaked_headings: vec![],
        };
        let refusal = seeded_refusal(&frame, route);
        assert!(refusal.contains(&format!(
            "seeded {}: inactive route painted through",
            route.url()
        )));
    }

    // All 6 single-color inactive-route leak branches must be refused.
    for (route, counts, expected_fragment) in [
        (
            ExpectedRoute::Home,
            FrameCounts {
                blue_banner: 1,
                ..clean_home
            },
            "inactive route painted through active / route",
        ),
        (
            ExpectedRoute::Home,
            FrameCounts {
                teal_banner: 1,
                ..clean_home
            },
            "inactive route painted through active / route",
        ),
        (
            ExpectedRoute::Detail,
            FrameCounts {
                red_beacon: 1,
                ..clean_detail
            },
            "inactive route painted through active /detail route",
        ),
        (
            ExpectedRoute::Detail,
            FrameCounts {
                teal_banner: 1,
                ..clean_detail
            },
            "inactive route painted through active /detail route",
        ),
        (
            ExpectedRoute::Other,
            FrameCounts {
                red_beacon: 1,
                ..clean_other
            },
            "inactive route painted through active /other route",
        ),
        (
            ExpectedRoute::Other,
            FrameCounts {
                blue_banner: 1,
                ..clean_other
            },
            "inactive route painted through active /other route",
        ),
    ] {
        let err = verify_route_pixels(route, counts, "seeded").expect_err(&format!(
            "missed one inactive pixel on {route:?}: {counts:?}"
        ));
        assert!(err.contains(expected_fragment), "{route:?}: {err}");
    }

    // Wrong or missing active-route marker must fail even when route banners match.
    let stale_other_marker = FrameCounts {
        teal_banner: 20_000,
        green_marker: 4_000,
        ..Default::default()
    };
    assert!(
        verify_route_pixels(ExpectedRoute::Other, stale_other_marker, "stale")
            .unwrap_err()
            .contains("active-route compositor marker not settled")
    );

    let blank = FrameCounts::default();
    assert!(verify_route_pixels(ExpectedRoute::Home, blank, "blank").is_err());
    assert!(verify_route_pixels(ExpectedRoute::Detail, blank, "blank").is_err());
    assert!(verify_route_pixels(ExpectedRoute::Other, blank, "blank").is_err());

    // Both initial and late leaks must leave the failing screenshot for inspection.
    let shot_dir = tempfile::tempdir().unwrap();
    let kept_shot = shot_dir.path().join("first.png");
    let kept_confirm = shot_dir.path().join("confirm.png");
    fs::write(&kept_shot, b"png").unwrap();
    fs::write(&kept_confirm, b"png").unwrap();
    let late_leak = [WalkFrame {
        url: "/detail".into(),
        first_counts: clean_detail,
        confirmed_counts: FrameCounts {
            red_beacon: 10,
            ..clean_detail
        },
        shot_path: kept_shot.clone(),
        confirm_path: kept_confirm.clone(),
        heading_shown: true,
        leaked_headings: Vec::new(),
    }];
    let late_err = verify_walk_frames(&late_leak, &[ExpectedRoute::Detail], "late").unwrap_err();
    assert!(
        late_err.contains(&kept_confirm.display().to_string()),
        "{late_err}"
    );
    assert!(
        kept_confirm.exists(),
        "failing confirmation screenshot must be retained"
    );

    let transient_leak = [WalkFrame {
        url: "/detail".into(),
        first_counts: FrameCounts {
            red_beacon: 10,
            ..clean_detail
        },
        confirmed_counts: clean_detail,
        shot_path: kept_shot.clone(),
        confirm_path: kept_confirm.clone(),
        heading_shown: true,
        leaked_headings: Vec::new(),
    }];
    let transient_err =
        verify_walk_frames(&transient_leak, &[ExpectedRoute::Detail], "transient").unwrap_err();
    assert!(
        transient_err.contains(&kept_shot.display().to_string()),
        "{transient_err}"
    );
    assert!(
        kept_shot.exists(),
        "failing initial screenshot must be retained"
    );

    let wrong_url = [WalkFrame {
        url: "/wrong".into(),
        first_counts: clean_detail,
        confirmed_counts: clean_detail,
        shot_path: PathBuf::new(),
        confirm_path: PathBuf::new(),
        heading_shown: true,
        leaked_headings: Vec::new(),
    }];
    assert!(verify_walk_frames(&wrong_url, &[ExpectedRoute::Detail], "url").is_err());

    let missing_heading = [WalkFrame {
        url: "/detail".into(),
        first_counts: clean_detail,
        confirmed_counts: clean_detail,
        shot_path: PathBuf::new(),
        confirm_path: PathBuf::new(),
        heading_shown: false,
        leaked_headings: Vec::new(),
    }];
    assert!(verify_walk_frames(&missing_heading, &[ExpectedRoute::Detail], "heading").is_err());

    let leaked_heading = [WalkFrame {
        url: "/detail".into(),
        first_counts: clean_detail,
        confirmed_counts: clean_detail,
        shot_path: PathBuf::new(),
        confirm_path: PathBuf::new(),
        heading_shown: true,
        leaked_headings: vec!["Home Active"],
    }];
    assert!(verify_walk_frames(&leaked_heading, &[ExpectedRoute::Detail], "leaked").is_err());
}

fn write_test_png(
    path: &Path,
    width: u32,
    height: u32,
    color_type: png::ColorType,
    bit_depth: png::BitDepth,
    data: &[u8],
) {
    let file = fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(color_type);
    encoder.set_depth(bit_depth);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(data).unwrap();
}

#[test]
fn png_decoder_and_content_crop() {
    let dir = tempfile::tempdir().unwrap();

    // 8-bit RGB PNG with 2x2 pixels: red, blue, teal, green.
    let rgb_path = dir.path().join("rgb.png");
    let rgb_data = [
        0xdc, 0x26, 0x26, 0x1d, 0x4e, 0xd8, 0x0d, 0x94, 0x88, 0x16, 0xa3, 0x4a,
    ];
    write_test_png(
        &rgb_path,
        2,
        2,
        png::ColorType::Rgb,
        png::BitDepth::Eight,
        &rgb_data,
    );
    assert_eq!(
        read_png_counts(&rgb_path, None).unwrap(),
        FrameCounts {
            red_beacon: 1,
            blue_banner: 1,
            teal_banner: 1,
            green_marker: 1,
            purple_marker: 0,
            amber_marker: 0,
        }
    );

    // Content crop excludes the top row (status-bar area) and keeps only the bottom row.
    let record = json!({"scale": 2.0, "contentArea": [0.0, 0.5, 1.0, 0.5]});
    let crop = ContentCrop::from_record(&record).unwrap();
    assert_eq!(
        read_png_counts(&rgb_path, Some(crop)).unwrap(),
        FrameCounts {
            red_beacon: 0,
            blue_banner: 0,
            teal_banner: 1,
            green_marker: 1,
            purple_marker: 0,
            amber_marker: 0,
        }
    );

    // 8-bit RGBA PNG: translucent purple ignored, opaque amber counted.
    let rgba_path = dir.path().join("rgba.png");
    let rgba_data = [0x93, 0x33, 0xea, 128, 0xd9, 0x77, 0x06, 255];
    write_test_png(
        &rgba_path,
        2,
        1,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        &rgba_data,
    );
    assert_eq!(
        read_png_counts(&rgba_path, None).unwrap(),
        FrameCounts {
            amber_marker: 1,
            ..Default::default()
        }
    );

    // 16-bit RGB PNG decoded with full 16-bit precision before RGB reduction.
    let rgb16_path = dir.path().join("rgb16.png");
    let rgb16_data = [0x93, 0x93, 0x33, 0x33, 0xea, 0xea];
    write_test_png(
        &rgb16_path,
        1,
        1,
        png::ColorType::Rgb,
        png::BitDepth::Sixteen,
        &rgb16_data,
    );
    assert_eq!(
        read_png_counts(&rgb16_path, None).unwrap(),
        FrameCounts {
            purple_marker: 1,
            ..Default::default()
        }
    );

    // 16-bit RGBA PNG checks original 16-bit alpha before precision reduction:
    // alpha 65280 (0xFF00) and 65534 (0xFFFE) are non-opaque and ignored; only 65535 (0xFFFF) counts.
    let rgba16_path = dir.path().join("rgba16.png");
    let rgba16_data = [
        0xdc, 0xdc, 0x26, 0x26, 0x26, 0x26, 0xff, 0x00, // alpha 65280
        0xdc, 0xdc, 0x26, 0x26, 0x26, 0x26, 0xff, 0xfe, // alpha 65534
        0xdc, 0xdc, 0x26, 0x26, 0x26, 0x26, 0xff, 0xff, // alpha 65535
    ];
    write_test_png(
        &rgba16_path,
        3,
        1,
        png::ColorType::Rgba,
        png::BitDepth::Sixteen,
        &rgba16_data,
    );
    assert_eq!(
        read_png_counts(&rgba16_path, None).unwrap(),
        FrameCounts {
            red_beacon: 1,
            ..Default::default()
        }
    );

    assert!(
        ContentCrop::from_record(&json!({"scale": 0.0, "contentArea": [0, 0, 10, 10]})).is_err()
    );
    assert!(
        ContentCrop::from_record(&json!({"scale": 2.0, "contentArea": [0, 0, 0, 10]})).is_err()
    );
}

#[test]
fn seed_patch_registered_and_applies() {
    let reg = build::seed_patches::registry();
    assert!(
        reg.contains_seed(SEED_NAME),
        "{SEED_NAME} must be registered in apple/tests/seed_patches.json"
    );
    let source = fs::read_to_string(root().join("apple/swift/ApplierApply.swift"))
        .expect("read apple/swift/ApplierApply.swift");
    let patched = build::seed_patches::apply_to_source(
        "ApplierApply.swift",
        &source,
        build::seed_patches::SeedSelection::Only(SEED_NAME),
    )
    .expect("apply ios-inactive-route-paint-through patch to ApplierApply.swift");
    assert!(
        patched.contains(&format!("seeded(\"{SEED_NAME}\")")),
        "patched ApplierApply.swift must guard entryPlacement with {SEED_NAME}"
    );
    let all = build::seed_patches::apply_to_source(
        "ApplierApply.swift",
        &source,
        build::seed_patches::SeedSelection::All,
    )
    .expect("apply all seed patches to ApplierApply.swift");
    assert!(
        all.contains(&format!("seeded(\"{SEED_NAME}\")")),
        "SeedSelection::All must keep {SEED_NAME} in ApplierApply.swift"
    );
}
