//! AppKit wake selection and display assertion (LLP 1172.008.001 D2).
use exact_macos::{
    build::{emit_links, preview_recipe_args},
    MacosAppConfig,
};
use std::path::Path;

#[test]
fn only_bound_plans_link_the_reader_for_the_selected_session() {
    let hello = contract::compile_path(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract"),
    )
    .unwrap();
    let config = MacosAppConfig::defaults_for("Player");
    let plain = contract::compile("component App:\n  view:\n    text \"Play\" wakelock=\"none\"\n")
        .unwrap();
    let list = contract::compile(
        r#"component App:
  state on = true
  view:
    column wakelock=(on ? "screen" : "none"):
      list virtualized=true height=200:
        for i in range(80) key=i:
          text i
"#,
    )
    .unwrap();
    for (plan, release, prefix) in [
        (&hello, true, None),
        (&hello, false, None),
        (&plain, true, Some("exact_session_")),
        (&list, false, Some("exact_clock_shown_")),
        (&list, true, Some("exact_worker_")),
    ] {
        let (product, args) = preview_recipe_args(plan, &config, release).unwrap();
        let (header, swift) = emit_links(&product);
        assert_eq!(
            args.iter().any(|a| a.contains("exact_wakelock")),
            prefix.is_some()
        );
        assert_eq!(header.contains("ExactWakeRecord"), prefix.is_some());
        assert_eq!(
            swift.contains("IOPMAssertionCreateWithName"),
            prefix.is_some()
        );
        if let Some(prefix) = prefix {
            assert!(
                header.contains(&format!("bool {prefix}wakelock(")),
                "{header}"
            );
            assert!(swift.contains(&format!("let readWakelock = {prefix}wakelock")));
        }
    }
}

#[test]
fn shared_archives_refuse_a_plan_that_requires_the_reader() {
    let plan =
        contract::compile("component App:\n  view:\n    text \"Play\" wakelock=\"screen\"\n")
            .unwrap();
    let (selected, _) =
        preview_recipe_args(&plan, &MacosAppConfig::defaults_for("Player"), false).unwrap();
    let error = exact_apple_tool::build::core_archive_recipe("out", &selected.archive_plan, None)
        .unwrap_err();
    assert!(format!("{error:?}").contains("wakelock"));
}

#[test]
fn session_view_samples_and_releases_at_each_wake_boundary() {
    let wake = include_str!("../swift/Wakelock.swift");
    assert!(wake.contains("window.occlusionState.contains(.visible)"));
    assert!(wake.contains("combiner.apply(current: assertion != nil)"));
    let source = include_str!("../swift/SessionView.swift");
    for (method, hook) in [
        ("viewDidMoveToWindow", "syncMacWakelock(self)"),
        ("take", "defer {\n      syncMacWakelock(self)"),
        ("retireWindow", "closeMacWakelock(self)"),
        ("teardownForTermination", "closeMacWakelock(self)"),
    ] {
        let start = format!("func {method}() {{");
        let (_, rest) = source.split_once(&start).unwrap();
        let (body, _) = rest.split_once("\n  }").unwrap();
        assert!(body.contains(hook), "{method} must call {hook}");
    }
}

#[test]
#[cfg(target_os = "macos")]
fn visible_windows_share_one_display_assertion() {
    use std::process::Command;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("wake");
    let status = Command::new("xcrun")
        .args(["swiftc", "-parse-as-library", "-swift-version", "5"])
        .arg("-whole-module-optimization")
        .arg(root.join("../../apple/wakelock/WakeCombiner.swift"))
        .arg(root.join("swift/Wakelock.swift"))
        .arg(root.join("tests/WakelockWindow.swift"))
        .arg("-o")
        .arg(&binary)
        .status()
        .unwrap();
    assert!(status.success());
    assert!(Command::new(binary).status().unwrap().success());
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires a stripped release Hello executable and the parent byte count"]
fn stripped_hello_has_no_display_sleep_code_or_growth() {
    use std::{env, fs, process::Command};
    let binary = env::var_os("EXACT_HELLO_EXECUTABLE").unwrap();
    let baseline: u64 = env::var("EXACT_HELLO_BYTES").unwrap().parse().unwrap();
    for tool in ["/usr/bin/nm", "/usr/bin/strings"] {
        let output = Command::new(tool).arg(&binary).output().unwrap();
        assert!(output.status.success() && !output.stdout.is_empty());
        let symbols = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
        for name in ["_wakelock", "macwakelock", "wakecombiner", "iopmassertion"] {
            assert!(!symbols.contains(name), "Hello linked {name}");
        }
    }
    assert_eq!(fs::metadata(binary).unwrap().len(), baseline);
}
