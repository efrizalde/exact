use exact_apple_tool::simulator::{simctl, Simulator};
use exact_apple_tool::{root, run_swift, sdk_tool, strings, Result};
use std::fs;
use std::path::{Path, PathBuf};

fn compile_sim_swift(sdk: &str, files: &[&Path], defines: &[&str], out: &Path) -> Result<()> {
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
    for file in files {
        args.push(file.display().to_string());
    }
    args.push("-o".into());
    args.push(out.display().to_string());
    run_swift(&args, out.parent().unwrap_or_else(|| Path::new("."))).map(|_| ())
}

#[test]
#[ignore = "exercises passive header readout lifecycle, announcements, pruning, bar layout, and W1 seeds on an iOS simulator"]
fn readout_applier_lifecycle_and_refuses_seeds() -> Result<()> {
    let sdk = sdk_tool(
        "xcrun",
        &strings(&["--sdk", "iphonesimulator", "--show-sdk-path"]),
    )?;
    let r = root();
    let files = [
        r.join("apple/swift/ApplierApply.swift"),
        r.join("apple/swift/Chrome.swift"),
        r.join("apple/swift/ChromeReadout.swift"),
        r.join("apple/swift/Accessibility.swift"),
        r.join("apple/swift/ChromeBadge.swift"),
        r.join("apple/swift/NoTestIdentifiers.swift"),
        r.join("apple/tool/tests/navigation/ReadoutApplierProbe.swift"),
    ];
    let sources: Vec<String> = files[..4]
        .iter()
        .map(|p| fs::read_to_string(p).unwrap())
        .collect();
    let base_defines = ["NAVIGATION", "NAV_CHROME", "ACCESSIBILITY"];
    let hidden_defines = [
        "NAVIGATION",
        "NAV_CHROME",
        "ACCESSIBILITY",
        "ACCESSIBILITY_HIDDEN",
    ];
    let status_defines = [
        "NAVIGATION",
        "NAV_CHROME",
        "ACCESSIBILITY",
        "STATUS_ANNOUNCEMENTS",
        "STATUS_OBSERVATION",
    ];
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let bin = tmp.path().join("readout_applier");
    let bin_hidden = tmp.path().join("readout_applier_hidden");
    let bin_status = tmp.path().join("readout_applier_status");
    let refs: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    compile_sim_swift(&sdk, &refs, &base_defines, &bin)?;
    compile_sim_swift(&sdk, &refs, &hidden_defines, &bin_hidden)?;
    compile_sim_swift(&sdk, &refs, &status_defines, &bin_status)?;

    // Also confirm a non-status navigation build (without ChromeReadout.swift) compiles cleanly.
    let no_readout_refs: Vec<&Path> = files
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != 2)
        .map(|(_, p)| p.as_path())
        .collect();
    let no_readout_bin = tmp.path().join("no_readout_compile_check");
    compile_sim_swift(&sdk, &no_readout_refs, &base_defines, &no_readout_bin)?;

    // mode: 0=base, 1=hidden, 2=status
    let seeds: &[(&str, usize, u8, &str, &str, &str)] = &[
        (
            "reparent-owned-readout",
            0,
            0,
            "if let snapshot, chromeOwnsReadoutView(self, id, object),\n        chromeReadoutRoute(self, id, snapshot) != nil\n      {\n        return target\n      }",
            "if let snapshot { let _ = chromeOwnsReadoutView(self, id, object) }",
            "subsequent mount reparented bar-owned readout into header",
        ),
        (
            "drop-replacement-reproject",
            0,
            0,
            // A role update also marks the ancestor route. Drop the replacement after both paths.
            "itemRoutes: itemRoutes, gates: gates,",
            "itemRoutes: itemRoutes.subtracting(readoutRoutes), gates: gates,",
            "in-place readout view replacement did not re-project bar item",
        ),
        (
            "keep-readout-hidden",
            0,
            0,
            "let readoutHidden = chromeReadoutInert(self, id, snapshot)",
            "let readoutHidden: Bool? = nil",
            "mounted passive readout stayed accessibilityElementsHidden under covered header",
        ),
        (
            "present-access-ignores-readout",
            3,
            0,
            "(inert() ?? chromeReadoutInert(self, id, snapshot) ?? snapshot.inert(id))",
            "(inert() ?? snapshot.inert(id))",
            "presentAccess on readout text update must keep accessibilityElementsHidden false",
        ),
        (
            "project-hidden-ignores-readout",
            3,
            1,
            "(inert?(id) ?? chromeReadoutInert(self, id, scene) ?? scene.inert(id))",
            "(inert?(id) ?? scene.inert(id))",
            "mounted passive readout stayed accessibilityElementsHidden under covered header",
        ),
        (
            "status-ignores-readout",
            3,
            2,
            "statusExposed(id, role, in: scene)",
            "accessExposed(id, in: scene)",
            "Frame 1 must announce visible header status readout once",
        ),
        (
            "drop-uncover-remount",
            1,
            0,
            "remountReleasedReadoutsHook(self, s)",
            "let _ = s",
            "uncovering header must remount live readout into headerView at its scene frame",
        ),
        (
            "prune-skips-readout-release",
            1,
            0,
            "if trackReadouts, !keep {",
            "if false && trackReadouts, !keep {",
            "controller pruning must remount surviving readout into headerView at its scene frame",
        ),
        (
            "hide-custom-view",
            1,
            0,
            "view.isUserInteractionEnabled = false",
            "view.isUserInteractionEnabled = false; view.isHidden = true",
            "must be visible with non-empty bounds inside navigation bar",
        ),
        (
            "drop-node-removal-route",
            0,
            0,
            // Updating the header's child list can also mark this route.
            "itemRoutes: itemRoutes, gates: gates,",
            "itemRoutes: itemRoutes.subtracting(removedChromeItemRoutes), gates: gates,",
            "node-only removal left stale readout in navigation bar",
        ),
        (
            "pool-bar-readout",
            0,
            0,
            "&& (chromeOwnsReadoutView(self, id, view) || !poolRemovedView(id, view))",
            "&& !poolRemovedView(id, view)",
            "bar-owned readout view was pooled",
        ),
    ];
    let mut mutants = Vec::new();
    for &(name, file_idx, mode, old, new, failure) in seeds {
        let src = &sources[file_idx];
        assert_eq!(src.matches(old).count(), 1, "seed {name}: {old}");
        let seed_path = tmp.path().join(format!("Seed-{name}.swift"));
        fs::write(&seed_path, src.replacen(old, new, 1)).map_err(|e| e.to_string())?;
        let mut seed_files = files.clone();
        seed_files[file_idx] = seed_path;
        let seed_refs: Vec<&Path> = seed_files.iter().map(PathBuf::as_path).collect();
        let mutant = tmp.path().join(format!("readout_applier_{name}"));
        let defines: &[&str] = match mode {
            1 => &hidden_defines,
            2 => &status_defines,
            _ => &base_defines,
        };
        compile_sim_swift(&sdk, &seed_refs, defines, &mutant)?;
        mutants.push((name, mutant, failure));
    }

    let mut sim = Simulator::fresh_named("readout-applier")?;
    let spawn = |p: &Path| simctl(&["spawn", &sim.id, p.to_str().unwrap()]);
    for (label, binary) in [
        ("base", &bin),
        ("hidden", &bin_hidden),
        ("status", &bin_status),
    ] {
        let stdout = spawn(binary)?;
        assert!(
            stdout.contains("READOUT_APPLIER_PASSED"),
            "readout applier probe ({label}) failed:\n{stdout}"
        );
    }
    for (name, mutant, failure) in mutants {
        let err = spawn(&mutant)
            .expect_err(&format!("seed {name} must fail"))
            .to_string();
        assert!(
            err.contains(failure),
            "seed {name} should fail with {failure:?}: {err}"
        );
    }
    sim.delete()
}
