use exact_apple_tool::simulator::{simctl, Simulator};
use exact_apple_tool::{root, run_swift, sdk_tool, strings, Result};
use std::fs;
use std::path::{Path, PathBuf};

fn compile_probe(
    sdk: &str,
    dir: &Path,
    glass_src: &str,
    button_src: &str,
    defines: &[&str],
    name: &str,
) -> Result<PathBuf> {
    let sub = dir.join(name);
    fs::create_dir_all(&sub).map_err(|e| e.to_string())?;
    let glass_path = sub.join("GlassHost.swift");
    let button_path = sub.join("Button.swift");
    fs::write(&glass_path, glass_src).map_err(|e| e.to_string())?;
    fs::write(&button_path, button_src).map_err(|e| e.to_string())?;
    let out = sub.join(name);
    let mut args: Vec<String> = strings(&[
        "swiftc",
        "-parse-as-library",
        "-sdk",
        sdk,
        "-target",
        "arm64-apple-ios16.0-simulator",
        "-swift-version",
        "5",
    ]);
    for define in defines {
        args.push("-D".into());
        args.push((*define).into());
    }
    for src in [
        glass_path,
        root().join("apple/glass/ButtonConfiguration.swift"),
        button_path,
        root().join("apple/swift/NativeAppearance.swift"),
        root().join("apple/tool/tests/navigation/GlassButtonProbe.swift"),
    ] {
        args.push(src.display().to_string());
    }
    args.push("-o".into());
    args.push(out.display().to_string());
    run_swift(&args, &sub)?;
    Ok(out)
}

#[test]
#[ignore = "exercises configured UIButton styling, WCAG contrast, and material hooks on an iOS simulator"]
fn configured_buttons_preserve_live_updates_disabled_contrast_and_legacy_title_guards() -> Result<()>
{
    let sdk = sdk_tool(
        "xcrun",
        &strings(&["--sdk", "iphonesimulator", "--show-sdk-path"]),
    )?;
    let glass_src = fs::read_to_string(root().join("apple/glass/GlassHost.swift"))
        .map_err(|e| e.to_string())?;
    let button_src =
        fs::read_to_string(root().join("apple/swift/Button.swift")).map_err(|e| e.to_string())?;
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;

    let full = ["APPEARANCE", "VISUAL_STYLE", "IMAGES", "BUTTON"];
    let no_visual = ["APPEARANCE", "IMAGES", "BUTTON"];
    let bin = compile_probe(&sdk, tmp.path(), &glass_src, &button_src, &full, "glass_ok")?;
    let no_visual_bin = compile_probe(
        &sdk,
        tmp.path(),
        &glass_src,
        &button_src,
        &no_visual,
        "glass_no_visual",
    )?;

    let seeds: Vec<(&str, String, String, &str)> = vec![
        (
            "no_handler_refresh",
            glass_src.replacen(
                "if button.configurationUpdateHandler != nil { button.setNeedsUpdateConfiguration() }",
                "",
                1,
            ),
            button_src.clone(),
            "handler did not re-run on live configuration update",
        ),
        (
            "no_disabled_fill",
            glass_src.replacen(
                "let keepFill = row.button_style == 4 || row.button_style == 8",
                "let keepFill = false",
                1,
            ),
            button_src.clone(),
            "disabled filled button lost fill",
        ),
        (
            "naive_srgb_luma",
            glass_src.replacen(
                "let crossover: CGFloat = 0.179128784747792",
                "let crossover: CGFloat = 0.72",
                1,
            ),
            button_src.clone(),
            "initial light green chose non-black foreground on bright green",
        ),
        (
            "no_srgb_linearize",
            glass_src.replacen(
                "return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)",
                "return c",
                1,
            ),
            button_src.clone(),
            "midtone #666666 must select white foreground via linear sRGB luminance",
        ),
        (
            "frozen_inherited_fill",
            glass_src.replacen(
                "let fill = config.baseBackgroundColor",
                "let fill = config.baseBackgroundColor ?? button.tintColor",
                1,
            ),
            button_src.clone(),
            "ancestor tint flip left disabled filled button foreground undrawn",
        ),
        (
            "no_preinstall_material_lookup",
            glass_src.replacen(
                "(session.snapshot?.row(id, .material) as ExactSceneMaterial?)?.button_style ?? 0 != 0",
                "false",
                1,
            ),
            button_src.clone(),
            "buttonFace must not overwrite legacy title before material configuration",
        ),
        (
            "no_legacy_title_clear",
            glass_src.replacen(
                "if button.configuration == nil, button.title(for: .normal) != nil {\n      button.setTitle(nil, for: .normal)\n    }",
                "",
                1,
            ),
            button_src.clone(),
            "plain-to-configured transition kept stale legacy title",
        ),
        (
            "retire_without_entry_guard",
            glass_src.replacen(
                "if entries[id] != nil { retire(id, restoringTo: hostView, on: session) }",
                "retire(id, restoringTo: hostView, on: session)",
                1,
            ),
            button_src.clone(),
            "Updated configuration was nil",
        ),
        (
            "no_configured_button_guard",
            glass_src.clone(),
            button_src.replacen(
                "guard button.configuration == nil && !usesButtonMaterialStyle(self, id) else { return }",
                "if false { return }",
                1,
            ),
            "legacy title writes must leave configured buttons alone",
        ),
    ];

    let mut seed_bins = Vec::with_capacity(seeds.len());
    for (name, g, b, expected) in &seeds {
        assert!(
            g != &glass_src || b != &button_src,
            "W1 seed anchor missing for {name}"
        );
        let built = compile_probe(&sdk, tmp.path(), g, b, &full, name)?;
        seed_bins.push((*name, built, *expected));
    }

    let mut sim = Simulator::fresh_named("glass-button")?;
    let spawn =
        |path: &Path| -> Result<String> { simctl(&["spawn", &sim.id, path.to_str().unwrap()]) };

    let stdout = spawn(&bin)?;
    assert!(
        stdout.contains("GLASS_BUTTON_PROBE_PASSED"),
        "missing pass sentinel:\n{stdout}"
    );
    let no_visual_out = spawn(&no_visual_bin)?;
    assert!(
        no_visual_out.contains("GLASS_BUTTON_NO_VISUAL_STYLE_PASSED"),
        "missing no-VISUAL_STYLE pass sentinel:\n{no_visual_out}"
    );

    for (name, seed_bin, expected) in seed_bins {
        let err = spawn(&seed_bin)
            .expect_err(&format!("W1 seed `{name}` must fail"))
            .to_string();
        assert!(
            err.contains(expected),
            "W1 seed `{name}` failed with unexpected error (expected `{expected}`):\n{err}"
        );
    }
    sim.delete()
}
