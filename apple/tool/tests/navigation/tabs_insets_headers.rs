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
#[ignore = "exercises lone native root scroll nomination and pre-push chrome items on an iOS simulator"]
fn chrome_nominates_lone_native_root_scroll_and_refuses_drop_seed() -> Result<()> {
    let sdk = sdk_tool(
        "xcrun",
        &strings(&["--sdk", "iphonesimulator", "--show-sdk-path"]),
    )?;
    let r = root();
    let chrome_path = r.join("apple/swift/Chrome.swift");
    let chrome_src = fs::read_to_string(&chrome_path).map_err(|e| e.to_string())?;
    let files = [
        r.join("modules/apple-runtime/ExactAppModules.swift"),
        r.join("apple/native-views/NativeProviders.swift"),
        r.join("apple/native-views/NativeMount.swift"),
        r.join("apple/native-views/NativeViewHost.swift"),
        chrome_path.clone(),
        r.join("apple/tool/tests/navigation/NativeRootScrollProbe.swift"),
    ];
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let bin = tmp.path().join("native_root_scroll");
    let refs: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    compile_sim_swift(&sdk, &refs, &[], &bin)?;

    let seed_files_vec: Vec<(&str, PathBuf, &str)> = {
        let mut out = Vec::new();
        let seeded = chrome_src.replace(
            "scroll ?? nativeRootScrollView(self, views[entry.node] ?? c.viewIfLoaded)",
            "scroll",
        );
        assert_ne!(seeded, chrome_src, "missing nativeRootScrollView anchor");
        let seed_path = tmp.path().join("ChromeSeed.swift");
        fs::write(&seed_path, seeded).map_err(|e| e.to_string())?;
        let mut seed_files = files.clone();
        seed_files[4] = seed_path;
        let seed_refs: Vec<&Path> = seed_files.iter().map(PathBuf::as_path).collect();
        let mutant = tmp.path().join("native_root_scroll_seed");
        compile_sim_swift(&sdk, &seed_refs, &[], &mutant)?;
        out.push((
            "drop-native-root-scroll",
            mutant,
            "missed lone native root scroll",
        ));

        for (name, anchor, replacement, expected) in [
            (
                "lose-top",
                "if adjusted != top",
                "if false",
                "nomination lost the top edge",
            ),
            (
                "reset-reader",
                "let top = reader.map { -$0.adjustedContentInset.top }",
                "let top = reader?.contentOffset.y",
                "nomination moved an interior reader",
            ),
            (
                "overwrite-controller",
                "reader.contentOffset.y == top",
                "true",
                "nomination overwrote a controller scroll",
            ),
            (
                "follow-new-end",
                "|| (fitted &&",
                "|| (false && fitted &&",
                "nomination pinned a previously fitting document",
            ),
            (
                "interrupt-gesture",
                "!reader.isTracking,",
                "true,",
                "nomination interrupted tracking",
            ),
        ] {
            assert_eq!(
                chrome_src.matches(anchor).count(),
                1,
                "missing {name} anchor"
            );
            fs::write(&seed_files[4], chrome_src.replace(anchor, replacement))
                .map_err(|e| e.to_string())?;
            let mutant = tmp.path().join(name);
            compile_sim_swift(&sdk, &seed_refs, &[], &mutant)?;
            out.push((name, mutant, expected));
        }

        let host_path = r.join("apple/native-views/NativeViewHost.swift");
        let host_src = fs::read_to_string(&host_path).map_err(|e| e.to_string())?;
        let old = "view is SceneNativeViewContainer || view is UIScrollView";
        assert_eq!(
            host_src.matches(old).count(),
            1,
            "missing affectsNativeRootScroll anchor"
        );
        let host_seed_path = tmp.path().join("NativeViewHostSeed.swift");
        fs::write(
            &host_seed_path,
            host_src.replacen(old, "view is SceneNativeViewContainer", 1),
        )
        .map_err(|e| e.to_string())?;
        let mut host_seed_files = files.clone();
        host_seed_files[3] = host_seed_path;
        let host_seed_refs: Vec<&Path> = host_seed_files.iter().map(PathBuf::as_path).collect();
        let host_mutant = tmp.path().join("native_root_scroll_ordinary_seed");
        compile_sim_swift(&sdk, &host_seed_refs, &[], &host_mutant)?;
        out.push((
            "ignore-ordinary-scroll-delta",
            host_mutant,
            "reparenting ordinary scroll beside native list must explicitly clear primary top scroll",
        ));
        out
    };

    let mut sim = Simulator::fresh_named("native-root-scroll")?;
    let spawn = |p: &Path| simctl(&["spawn", &sim.id, p.to_str().unwrap()]);
    let stdout = spawn(&bin)?;
    assert!(
        stdout.contains("NATIVE_ROOT_SCROLL_PASSED"),
        "native root scroll probe failed:\n{stdout}"
    );
    for (name, mutant, expected) in seed_files_vec {
        let seed_err = spawn(&mutant)
            .expect_err(&format!("seed {name} must fail"))
            .to_string();
        assert!(
            seed_err.contains(expected),
            "unexpected {name} seed error: {seed_err}"
        );
    }
    sim.delete()
}

#[test]
#[ignore = "exercises pre-push chrome bar items, disabled Back binding, and cover inset layout on an iOS simulator"]
fn pre_push_bar_items_back_guard_and_fixed_cover_insets_refuse_seeds() -> Result<()> {
    let sdk = sdk_tool(
        "xcrun",
        &strings(&["--sdk", "iphonesimulator", "--show-sdk-path"]),
    )?;
    let r = root();
    let nav_path = r.join("apple/swift/Navigation.swift");
    let nav_src = fs::read_to_string(&nav_path).map_err(|e| e.to_string())?;
    let files = [
        nav_path.clone(),
        r.join("apple/swift/Chrome.swift"),
        r.join("apple/swift/ModalPresent.swift"),
        r.join("apple/tool/tests/navigation/PrePushAndInsetProbe.swift"),
    ];
    let defines = ["NAV_CHROME", "BACK_GUARDS", "NATIVE_HINTS", "VIEWPORT"];
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let bin = tmp.path().join("pre_push_probe");
    let refs: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    compile_sim_swift(&sdk, &refs, &defines, &bin)?;

    let seeds = [
        (
            "drop-pre-push-items",
            "applyChromeBarItems(destination, routeNode: entry.node, chrome: bar, in: snapshot)",
            "let _ = bar",
            "pushAnimated must install destination bar items before pushViewController",
        ),
        (
            "drop-pre-push-back-binding",
            "bindChromeBackItem(destination, routeNode: entry.node, chrome: bar)",
            "let _ = bar",
            "pushAnimated must install disabled Back item before pushViewController",
        ),
        (
            "leak-diverged-nav",
            "interactiveDivergedNavs.removeValue(forKey: id)",
            "let _ = id",
            "switchPrimaryNavigation must clear interactiveDivergedNavs",
        ),
        (
            "stale-back-guard-owner",
            "(controller.navigationController ?? navigation[entry.outlet])",
            "navigation[entry.outlet]",
            "inactive tab root must not gain routeBackAction",
        ),
        (
            "mixed-window",
            "frame.size == rotatingFrom,",
            "false,",
            "rotation combined two different window sizes",
        ),
        (
            "stretch-outlet",
            "frame.size == rotatingFrom,",
            "true,",
            "rotation expanded a partial outlet",
        ),
        (
            "skip-containers-only",
            "if containersOnly { continue }",
            "let _ = containersOnly",
            "containersOnly layout must skip non-container outlet relayout",
        ),
    ];
    let mut mutants = Vec::new();
    for (name, old, new, failure) in seeds {
        assert_eq!(nav_src.matches(old).count(), 1, "seed {name}: {old}");
        let seed_path = tmp.path().join(format!("Navigation-{name}.swift"));
        fs::write(&seed_path, nav_src.replacen(old, new, 1)).map_err(|e| e.to_string())?;
        let mut seed_files = files.clone();
        seed_files[0] = seed_path;
        let seed_refs: Vec<&Path> = seed_files.iter().map(PathBuf::as_path).collect();
        let mutant = tmp.path().join(format!("pre_push_{name}"));
        compile_sim_swift(&sdk, &seed_refs, &defines, &mutant)?;
        mutants.push((name, mutant, failure));
    }

    let mut sim = Simulator::fresh_named("pre-push-insets")?;
    let spawn = |p: &Path| simctl(&["spawn", &sim.id, p.to_str().unwrap()]);
    let stdout = spawn(&bin)?;
    assert!(
        stdout.contains("PRE_PUSH_AND_INSET_PASSED"),
        "pre-push probe failed:\n{stdout}"
    );
    for (name, mutant, failure) in mutants {
        let seed_err = spawn(&mutant)
            .expect_err(&format!("seed {name} must fail"))
            .to_string();
        assert!(
            seed_err.contains(failure),
            "seed {name} should fail with {failure:?}: {seed_err}"
        );
    }
    sim.delete()
}
