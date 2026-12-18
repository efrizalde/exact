#![cfg(target_os = "macos")]

//! End-to-end iOS compile, P9 symbol-isolation, and real iOS Simulator runtime probe tests for
//! native tactile press feedback (`Table::PressFeedback`) and CSS keyframe / exit animations
//! (`Table::KeyframeAnim`, `apple/motion/MotionHost.swift`, generated `MotionWire.swift`).

#[path = "motion_ios/probe.rs"]
mod probe;

use exact_apple_tool::build::{self, Options};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn nm_symbols(binary: &Path) -> String {
    let out = Command::new("xcrun")
        .args(["nm", binary.to_str().unwrap()])
        .output()
        .expect("xcrun nm");
    assert!(
        out.status.success(),
        "xcrun nm failed on {}: {}",
        binary.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

// Swift can abbreviate Motion in MotionWire and MotionHost when the module
// name starts with Motion. Keep both names visible in nm and the link map.
const MOTION_APP_NAME: &str = "press-keyframes";
const MOTION_APP_SOURCE: &str = r##"keyframes onboardingIn
  from opacity=0 translate="0 12px"
  to opacity=1 translate="0 0"

keyframes cardExit
  from opacity=1 scale=1
  to opacity=0 scale=0.92

component App
  state still = false
  state show = true
  action toggle
    still = !still
    show = !show
  view
    column width=320 height=480 background-color="#ffffff"
      box animation=(still ? "none" : "onboardingIn 400ms ease-out 120ms both") width=280 height=80 background-color="#f3f4f6" border-radius=12
        text "Welcome"
      if show
        box -exact-exit-animation="cardExit 200ms ease-in forwards" width=280 height=60 background-color="#dbeafe" border-radius=8
          text "Leaving card"
      button press=toggle -exact-press-opacity=0.72 width=200 height=48 background-color="#2563eb" border-radius=10
        :active
          scale=0.96
          background-color="light-dark(#1d4ed8, #1e40af)"
        text "Continue" color="#ffffff"
"##;

fn compile_contract(name: &str, source: &str) -> exact_apple_tool::Result<PathBuf> {
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let app_dir = tmp.path().join(name);
    fs::create_dir_all(&app_dir).map_err(|e| e.to_string())?;
    let contract_path = app_dir.join("app.contract");
    fs::write(&contract_path, source).map_err(|e| e.to_string())?;
    build::compile_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        name,
        &contract_path,
    )?;
    Ok(build::product_directory("compile-only")
        .join(format!("simulator-{name}-release"))
        .join("ExactHello.o"))
}

#[test]
fn applier_remove_captures_exit_motion_before_retiring_navigation_or_image() {
    let applier_apply =
        fs::read_to_string(repo_root().join("apple/swift/ApplierApply.swift")).unwrap();
    let (_, remove_body) = applier_apply
        .split_once("func remove(_ id: UInt32)")
        .expect("func remove in ApplierApply.swift");
    let remove_body = remove_body
        .split_once("func platformFont(")
        .map_or(remove_body, |(head, _)| head);
    let prep = remove_body
        .find("prepareExitMotionHook(")
        .expect("prepareExitMotionHook call in remove()");
    let cancel_img = remove_body
        .find("cancelImage()")
        .expect("cancelImage call in remove()");
    let retire_nav = remove_body
        .find("retireNavigationView(")
        .expect("retireNavigationView call in remove()");
    let retire_motion = remove_body
        .find("retireMotionHook(")
        .expect("retireMotionHook call in remove()");
    assert!(
        prep < cancel_img && prep < retire_nav && retire_nav < retire_motion,
        "prepareExitMotionHook ({prep}) must run before cancelImage ({cancel_img}) and retireNavigationView ({retire_nav}), before retireMotionHook ({retire_motion})"
    );
    let row_recycle = fs::read_to_string(repo_root().join("apple/swift/RowRecycle.swift")).unwrap();
    assert!(
        !row_recycle.contains("layer.removeAllAnimations()"),
        "RowRecycle.swift must not unconditionally call layer.removeAllAnimations() for non-motion list apps"
    );
    assert!(
        row_recycle.contains("resetPooledLayerMotion("),
        "RowRecycle.swift must delegate pooled layer animation cleanup to opt-in resetPooledLayerMotion"
    );
}

#[test]
fn ios_press_feedback_and_keyframes_app_compiles_with_motion_symbols() {
    let obj = compile_contract(MOTION_APP_NAME, MOTION_APP_SOURCE).expect(
        "iOS app with press feedback, conditional keyframes, and exit animation must compile",
    );
    let syms = nm_symbols(&obj);
    let host_count = syms.lines().filter(|l| l.contains("MotionHost")).count();
    let wire_count = syms.lines().filter(|l| l.contains("MotionWire")).count();
    assert!(
        host_count > 0 && wire_count > 0,
        "motion app object must link MotionHost (>0, got {host_count}) and MotionWire (>0, got {wire_count})"
    );
    let capture = b"drawViewHierarchyInRect:afterScreenUpdates:";
    let bytes = fs::read(obj).unwrap();
    assert!(
        !bytes.windows(capture.len()).any(|word| word == capture),
        "motion without box shadows must omit hierarchy capture"
    );
}

#[test]
fn ios_hello_compiles_without_motion_host_symbols() {
    let hello = repo_root().join("apps/hello/app.contract");
    build::compile_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "hello-no-motion",
        &hello,
    )
    .expect("apps/hello compiles cleanly");
    let obj = build::product_directory("compile-only")
        .join("simulator-hello-no-motion-release")
        .join("ExactHello.o");
    let syms = nm_symbols(&obj);
    for forbidden in [
        "MotionHost",
        "MotionWire",
        "syncMotionApplyHook",
        "reapplyMotionTransformsHook",
        "prepareExitMotionHook",
        "retireMotionHook",
        "resetPooledLayerMotion",
    ] {
        let count = syms.lines().filter(|l| l.contains(forbidden)).count();
        assert_eq!(
            count, 0,
            "P9 violation: apps/hello compiled object contains {count} `{forbidden}` symbols"
        );
    }
}

#[test]
fn ios_linked_products_verify_p9_motion_symbol_isolation() {
    let opts = Options {
        simulator: true,
        development: false,
        reference: false,
    };

    // 1. Linked release Mach-O product + ld64 link.map for apps/hello MUST contain 0 motion symbols.
    let hello_contract = repo_root().join("apps/hello/app.contract");
    let hello_product = build::build_app_core_from(opts, "hello-p9-motion", &hello_contract)
        .expect("link apps/hello core product");
    let hello_syms = nm_symbols(&hello_product.executable);
    let hello_map = String::from_utf8_lossy(
        &fs::read(hello_product.bundle.parent().unwrap().join("link.map"))
            .expect("read apps/hello link.map"),
    )
    .into_owned();
    for forbidden in [
        "MotionHost",
        "MotionWire",
        "MotionAnimSpec",
        "CAKeyframeAnimation",
        "UIAccessibilityIsReduceMotionEnabled",
    ] {
        let nm_count = hello_syms.lines().filter(|l| l.contains(forbidden)).count();
        assert_eq!(
            nm_count,
            0,
            "P9 violation: linked apps/hello executable {} contains {nm_count} `{forbidden}` nm symbols",
            hello_product.executable.display()
        );
        let map_count = hello_map.lines().filter(|l| l.contains(forbidden)).count();
        assert_eq!(
            map_count, 0,
            "P9 violation: apps/hello link.map contains {map_count} `{forbidden}` linked symbols"
        );
    }

    // 2. Linked release Mach-O product + ld64 link.map for a motion app MUST link MotionHost & MotionWire.
    let tmp = tempfile::tempdir().expect("tempdir");
    let app_dir = tmp.path().join(MOTION_APP_NAME);
    fs::create_dir_all(&app_dir).unwrap();
    let motion_contract = app_dir.join("app.contract");
    fs::write(&motion_contract, MOTION_APP_SOURCE).unwrap();
    let motion_product = build::build_app_core_from(opts, "motion-p9-linked", &motion_contract)
        .expect("link motion core product");
    let motion_syms = nm_symbols(&motion_product.executable);
    let ca_count = motion_syms
        .lines()
        .filter(|l| l.contains("CAKeyframeAnimation"))
        .count();
    let rm_count = motion_syms
        .lines()
        .filter(|l| l.contains("UIAccessibilityIsReduceMotionEnabled"))
        .count();
    assert!(
        ca_count > 0 && rm_count > 0,
        "linked motion executable {} must reference CAKeyframeAnimation (>0, got {ca_count}) and UIAccessibilityIsReduceMotionEnabled (>0, got {rm_count})",
        motion_product.executable.display()
    );
    let motion_map = String::from_utf8_lossy(
        &fs::read(motion_product.bundle.parent().unwrap().join("link.map"))
            .expect("read motion link.map"),
    )
    .into_owned();
    let host_count = motion_map
        .lines()
        .filter(|l| l.contains("MotionHost"))
        .count();
    let wire_count = motion_map
        .lines()
        .filter(|l| l.contains("MotionWire"))
        .count();
    assert!(
        host_count > 0 && wire_count > 0,
        "linked motion product link.map must contain MotionHost (>0, got {host_count}) and MotionWire (>0, got {wire_count})"
    );
}

#[test]
#[ignore = "requires macOS iOS Simulator runtime"]
fn ios_simulator_motion_host_runtime_probe() {
    probe::run_ios_simulator_motion_host_probe();
}
