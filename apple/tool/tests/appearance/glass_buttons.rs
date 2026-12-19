use exact_apple_tool::simulator::{simctl, Simulator};
use exact_apple_tool::{root, run_swift, sdk_tool, strings, Result};
use std::fs;
use std::path::{Path, PathBuf};

const GLASS: &str = "apple/glass/GlassHost.swift";
const CONFIGURATION: &str = "apple/glass/ButtonConfiguration.swift";
const BUTTON: &str = "apple/swift/Button.swift";

struct Seed {
    name: &'static str,
    file: &'static str,
    find: &'static str,
    replace: &'static str,
    expected: &'static str,
}

const SEEDS: &[Seed] = &[
    Seed {
        name: "no_handler_refresh",
        file: GLASS,
        find: "if button.configurationUpdateHandler != nil { button.setNeedsUpdateConfiguration() }",
        replace: "",
        expected: "handler did not re-run on live configuration update",
    },
    Seed {
        name: "no_disabled_fill",
        file: GLASS,
        find: "let keepFill = row.button_style == 4 || row.button_style == 8",
        replace: "let keepFill = false",
        expected: "disabled filled button lost fill",
    },
    Seed {
        name: "naive_srgb_luma",
        file: GLASS,
        find: "let crossover: CGFloat = 0.179128784747792",
        replace: "let crossover: CGFloat = 0.72",
        expected: "initial light green chose non-black foreground on bright green",
    },
    Seed {
        name: "no_srgb_linearize",
        file: GLASS,
        find: "return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)",
        replace: "return c",
        expected: "midtone #666666 must select white foreground via linear sRGB luminance",
    },
    Seed {
        name: "frozen_inherited_fill",
        file: GLASS,
        find: "let fill = config.baseBackgroundColor",
        replace: "let fill = config.baseBackgroundColor ?? button.tintColor",
        expected: "ancestor tint flip left disabled filled button foreground undrawn",
    },
    Seed {
        name: "no_preinstall_material_lookup",
        file: GLASS,
        find: "(session.snapshot?.row(id, .material) as ExactSceneMaterial?)?.button_style ?? 0 != 0",
        replace: "false",
        expected: "buttonFace must not overwrite legacy title before material configuration",
    },
    Seed {
        name: "no_legacy_title_clear",
        file: CONFIGURATION,
        find: "if configuration == nil && title(for: .normal) != nil {",
        replace: "if false {",
        expected: "plain-to-configured transition kept stale legacy title",
    },
    Seed {
        name: "retire_without_entry_guard",
        file: GLASS,
        find: "if entries[id] != nil { retire(id, restoringTo: hostView, on: session) }",
        replace: "retire(id, restoringTo: hostView, on: session)",
        expected: "Updated configuration was nil",
    },
    Seed {
        name: "no_configured_button_guard",
        file: BUTTON,
        find: "guard button.configuration == nil && !usesButtonMaterialStyle(self, id) else { return }",
        replace: "if false { return }",
        expected: "legacy title writes must leave configured buttons alone",
    },
];

impl Seed {
    fn apply(&self) -> String {
        let source = fs::read_to_string(root().join(self.file)).unwrap_or_else(|error| {
            panic!("W1 seed {} cannot read {} ({error})", self.name, self.file)
        });
        assert_eq!(
            source.matches(self.find).count(),
            1,
            "W1 seed {} needs one match in {} for {:?}",
            self.name,
            self.file,
            self.find
        );
        assert_ne!(
            self.find, self.replace,
            "W1 seed {} changes nothing",
            self.name
        );
        source.replacen(self.find, self.replace, 1)
    }
}

#[test]
fn glass_button_seeds_match_their_sources_once() {
    for seed in SEEDS {
        seed.apply();
    }
}

fn compile_probe(
    sdk: &str,
    dir: &Path,
    defines: &[&str],
    name: &str,
    sources: &[PathBuf],
) -> Result<PathBuf> {
    let out = dir.join(name);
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
    for src in sources {
        args.push(src.display().to_string());
    }
    args.push("-o".into());
    args.push(out.display().to_string());
    run_swift(&args, dir)?;
    Ok(out)
}

#[test]
#[ignore = "exercises configured UIButton styling, WCAG contrast, and material hooks on an iOS simulator"]
fn configured_buttons_preserve_live_updates_disabled_contrast_and_legacy_title_guards() -> Result<()>
{
    let seeds: Vec<_> = SEEDS.iter().map(|seed| (seed, seed.apply())).collect();
    let sdk = sdk_tool(
        "xcrun",
        &strings(&["--sdk", "iphonesimulator", "--show-sdk-path"]),
    )?;
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let sources = [
        GLASS,
        CONFIGURATION,
        BUTTON,
        "apple/swift/NativeAppearance.swift",
        "apple/tool/tests/navigation/GlassButtonProbe.swift",
    ]
    .map(|file| root().join(file));
    let full = ["APPEARANCE", "VISUAL_STYLE", "IMAGES", "BUTTON"];
    let no_visual = ["APPEARANCE", "IMAGES", "BUTTON"];
    let bin = compile_probe(&sdk, tmp.path(), &full, "glass_ok", &sources)?;
    let no_visual_bin = compile_probe(&sdk, tmp.path(), &no_visual, "glass_no_visual", &sources)?;

    let mut seed_bins = Vec::with_capacity(seeds.len());
    for (seed, source) in seeds {
        let mut inputs = sources.clone();
        let original = root().join(seed.file);
        let input = inputs.iter_mut().find(|file| **file == original).unwrap();
        *input = tmp.path().join(format!("{}.swift", seed.name));
        fs::write(input, source).map_err(|e| e.to_string())?;
        let built = compile_probe(&sdk, tmp.path(), &full, seed.name, &inputs)?;
        seed_bins.push((seed.name, built, seed.expected));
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
        eprintln!("Refused {name} with {expected}");
    }
    sim.delete()
}
