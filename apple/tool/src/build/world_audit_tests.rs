//! Hostless W1 seeded-refusal tests for Apple release world admission (LLP 1225.002).

use super::*;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn header_derives_exact_world_exports_mechanically_including_1225_004_additions() {
    let header = include_str!("../../../world/include/exact_world.h");
    let exports = expected_world_exports(header).expect("derive exports from exact_world.h");
    for required in [
        "_exact_world_mount",
        "_exact_world_resize",
        "_exact_world_set_safe_area",
        "_exact_world_pointer",
        "_exact_world_key",
        "_exact_world_key_usage",
        "_exact_world_gamepad_ready",
        "_exact_world_gamepad_left",
        "_exact_world_gamepad_button",
        "_exact_world_gamepad_axis",
        "_exact_world_post_message",
        "_exact_world_take_record",
        "_exact_world_take_anchors",
        "_exact_world_take_haptics",
        "_exact_world_take_refusal",
        "_exact_world_ended",
        "_exact_world_frame_count",
        "_exact_world_set_visible",
        "_exact_world_set_suspended",
        "_exact_world_set_focus",
        "_exact_world_set_pressure",
        "_exact_world_audio_retain",
        "_exact_world_audio_configure",
        "_exact_world_audio_render_planar",
        "_exact_world_audio_set_interrupted",
        "_exact_world_audio_release",
        "_exact_world_close",
    ] {
        assert!(
            exports.contains(required),
            "header-derived set missing {required}: {exports:?}"
        );
    }
    assert_eq!(exports.len(), 27, "unexpected export drift: {exports:?}");
    assert!(expected_world_exports("/* exact_world_mount() */").is_err());
}

#[test]
fn seeded_verify_isolated_exports_refuses_empty_missing_partial_and_extra_globals() {
    let expected =
        expected_world_exports(include_str!("../../../world/include/exact_world.h")).unwrap();

    verify_isolated_exports(&expected, &expected).unwrap();
    let refusal = |found| {
        verify_isolated_exports(&found, &expected)
            .unwrap_err()
            .to_string()
    };
    assert!(refusal(BTreeSet::new()).contains("zero global symbols"));
    let mut missing = expected.clone();
    missing.remove("_exact_world_take_refusal");
    assert!(refusal(missing).contains("_exact_world_take_refusal"));
    let partial = BTreeSet::from(["_exact_world_mount".into(), "_exact_world_close".into()]);
    assert!(refusal(partial).contains("missing required"));
    for name in ["_exact_world_debug", "_rust_eh_personality"] {
        let mut extra = expected.clone();
        extra.insert(name.into());
        assert!(refusal(extra).contains(name));
    }
}

#[test]
fn seeded_audit_archive_symbols_refuses_empty_naga_and_dev_while_allowing_v12_guards() {
    // Valid archive containing all 5 V12 delivery guards passes.
    let clean = "\
exact_game_core-abc.o:
0000000000000000 T _exact_world_mount
0000000000000010 t exact_game_core::development::topic_reserved
0000000000000020 t exact_game_core::development::reserved
0000000000000030 t exact_game_core::development::capsule_input
0000000000000040 t exact_game_core::development::delivery
0000000000000050 t exact_game_core::development::recording
0000000000000060 t __ZN15exact_game_core11development14topic_reserved17h0123456789abcdefE
";
    assert_eq!(audit_archive_symbols(clean).unwrap(), 7);

    // W1 seed 1: headings-only (0 defined symbols) refused.
    assert!(audit_archive_symbols("foo.o:\nbar.o:\n")
        .unwrap_err()
        .to_string()
        .contains("zero defined symbols"));

    // A defined symbol can end in a colon just like an archive heading.
    assert!(
        audit_archive_symbols(&format!("{clean}0000000000000080 t _dev_driver_tail:\n"))
            .unwrap_err()
            .to_string()
            .contains("_dev_driver_tail:")
    );

    // W1 seed 2: local demangled naga symbol refused.
    let with_naga = format!("{clean}0000000000000090 t naga::front::wgsl::parse_str\n");
    assert!(audit_archive_symbols(&with_naga)
        .unwrap_err()
        .to_string()
        .contains("naga::"));

    // W1 seed 3: mangled 4naga symbol refused.
    let with_mangled_naga =
        format!("{clean}00000000000000a0 t __ZN4naga5front4wgsl9parse_str17hdeadbeefE\n");
    assert!(audit_archive_symbols(&with_mangled_naga)
        .unwrap_err()
        .to_string()
        .contains("4naga"));

    // W1 seed 4: non-V12 development handler refused.
    let with_dev = format!("{clean}00000000000000b0 t exact_game_core::development::event\n");
    assert!(audit_archive_symbols(&with_dev)
        .unwrap_err()
        .to_string()
        .contains("::development::"));

    // W1 seed 5: dev_driver refused.
    let with_driver = format!("{clean}00000000000000c0 T _dev_driver_attach\n");
    assert!(audit_archive_symbols(&with_driver)
        .unwrap_err()
        .to_string()
        .contains("dev_driver"));
}

#[test]
fn seeded_audit_object_bytes_catches_wgsl_and_dev_markers_outside_verified_shaders() {
    let fake_shaders = b"EXGSKEY1...EXMTLMNF...@vertex...".to_vec();
    let mut clean_obj = Vec::new();
    clean_obj.extend_from_slice(b"normal mach-o code and data");
    clean_obj.extend_from_slice(&fake_shaders);
    clean_obj.extend_from_slice(b"tail bytes");
    let excluded = find_embedded_ranges(&clean_obj, std::slice::from_ref(&fake_shaders));
    assert_eq!(excluded.len(), 1);
    audit_object_bytes(&clean_obj, &excluded, &["exact.dev/spawn"]).unwrap();

    // Planted WGSL outside verified shader range is refused.
    let mut with_wgsl = clean_obj.clone();
    with_wgsl.extend_from_slice(b"fn vs_main() {}");
    assert!(audit_object_bytes(&with_wgsl, &excluded, &[])
        .unwrap_err()
        .to_string()
        .contains("fn vs_main"));

    let mut with_vertex = clean_obj.clone();
    with_vertex.extend_from_slice(b"@vertex fn main()");
    assert!(audit_object_bytes(&with_vertex, &excluded, &[])
        .unwrap_err()
        .to_string()
        .contains("@vertex"));

    // Compute-only WGSL markers outside verified shader range are refused (LLP 1232.002 D2).
    let mut with_compute = clean_obj.clone();
    with_compute.extend_from_slice(b"@compute fn hist()");
    assert!(audit_object_bytes(&with_compute, &excluded, &[])
        .unwrap_err()
        .to_string()
        .contains("@compute"));

    let mut with_wg = clean_obj.clone();
    with_wg.extend_from_slice(b"@workgroup_size(8, 8, 1) fn k()");
    assert!(audit_object_bytes(&with_wg, &excluded, &[])
        .unwrap_err()
        .to_string()
        .contains("@workgroup_size"));

    // Planted development command marker is refused.
    let mut with_dev_marker = clean_obj.clone();
    with_dev_marker.extend_from_slice(b"exact.dev/spawn");
    assert!(
        audit_object_bytes(&with_dev_marker, &excluded, &["exact.dev/spawn"])
            .unwrap_err()
            .to_string()
            .contains("exact.dev/spawn")
    );
}

#[test]
fn rustflags_merge_filenames_targets_and_renderer_policies_hold() {
    // Unit-separator merging: CARGO_ENCODED_RUSTFLAGS takes precedence over RUSTFLAGS.
    let merged_enc = merged_encoded_rustflags(
        Some("-C\u{1f}opt-level=z"),
        Some("--should-be-ignored"),
        &["--cfg=exact_baked_shaders"],
    );
    assert_eq!(
        merged_enc,
        "-C\u{1f}opt-level=z\u{1f}--cfg=exact_baked_shaders"
    );

    // Plain RUSTFLAGS merges cleanly with '\u{1f}'.
    let merged_plain = merged_encoded_rustflags(
        None,
        Some("--remap-path-prefix=.=exact3 -C opt-level=z"),
        &["--cfg=exact_baked_shaders"],
    );
    assert_eq!(
        merged_plain,
        "--remap-path-prefix=.=exact3\u{1f}-C\u{1f}opt-level=z\u{1f}--cfg=exact_baked_shaders"
    );

    // Empty env produces clean extra flags.
    assert_eq!(
        merged_encoded_rustflags(None, None, &["--cfg=exact_baked_shaders"]),
        "--cfg=exact_baked_shaders"
    );

    // Build-owned shader bundle filenames ignore hostile surface names.
    assert_eq!(shader_bundle_filename(0), "world-0.shaders");
    assert_eq!(shader_bundle_filename(1), "world-1.shaders");

    // Supported vs unsupported Apple targets.
    assert_eq!(
        bake_target_name("aarch64-apple-ios-sim").unwrap(),
        "ios-sim"
    );
    assert_eq!(bake_target_name("aarch64-apple-ios").unwrap(), "ios");
    assert_eq!(bake_target_name("aarch64-apple-darwin").unwrap(), "macos");
    assert!(bake_target_name("x86_64-unknown-linux-gnu").is_err());

    // Live in-tree policies: Plant Life -> Baked, ChronoBounce -> Baked.
    let root = repo_root();
    assert_eq!(
        resolve_renderer_policy(
            &root.join("game/fixtures/plant-life"),
            "exact-game-plant-life"
        )
        .unwrap(),
        WorldRendererPolicy::Baked
    );
    assert_eq!(
        resolve_renderer_policy(&root.join("game/fixtures/chronobounce"), "chronobounce").unwrap(),
        WorldRendererPolicy::Baked
    );

    // Explicit renderer = "none" without renderer dependencies resolves to WorldRendererPolicy::None.
    let none_tmp = tempfile::tempdir().unwrap();
    fs::write(
        none_tmp.path().join("Cargo.toml"),
        "[package]\nname = \"shaderless-world\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.exact.world]\nrenderer = \"none\"\n",
    )
    .unwrap();
    assert_eq!(
        resolve_renderer_policy(none_tmp.path(), "shaderless-world").unwrap(),
        WorldRendererPolicy::None
    );

    // Seeded rendered crate missing bake_shaders example is refused.
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join("Cargo.toml"),
        "[package]\nname = \"bad-world\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nexact-game-render-core = { path = \".\" }\n",
    )
    .unwrap();
    assert!(resolve_renderer_policy(tmp.path(), "bad-world")
        .unwrap_err()
        .to_string()
        .contains("bake_shaders"));
}

#[test]
fn derive_world_dev_markers_extracts_exact_dev_topics_from_world_source() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(
        src.join("dev.rs"),
        r#"const T: &str = "exact.dev/spawn"; const U: &str = "exact.dev/teleport";"#,
    )
    .unwrap();
    let markers = derive_world_dev_markers(&[tmp.path().to_path_buf()]);
    assert_eq!(markers, vec!["exact.dev/spawn", "exact.dev/teleport"]);
}

#[test]
fn seeded_pre_embed_verifier_failure_refuses_build_before_include_bytes() {
    require_verifier_success(
        true,
        "exact-game-plant-life",
        "ios-sim",
        Path::new("world-0.shaders"),
    )
    .unwrap();
    let err = require_verifier_success(
        false,
        "exact-game-plant-life",
        "ios-sim",
        Path::new("world-0.shaders"),
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("pre-embed Metal shader verification failed"),
        "{err}"
    );
    assert!(err.contains("world-0.shaders"), "{err}");
}
