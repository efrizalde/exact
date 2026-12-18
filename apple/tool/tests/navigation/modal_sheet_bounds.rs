#![cfg(target_os = "macos")]

//! Automated iOS Simulator regression test for modal sheet container bounds propagation
//! (`apple/swift/Navigation.swift`, `apple/swift/ModalPresent.swift`, `apple/swift/App.swift`).
//!
//! Builds a probe `.app` bundle compiling production `Navigation.swift`, `ModalPresent.swift`,
//! and `SceneContent` inside a real `UIWindowScene` on an owned simulator and verifies:
//! A separate push case checks initial installation, split collapse, live pushes and late callbacks.
//! 1. Presenting a sheet triggers `exact_session_set_modal_bounds` with the actual
//!    presented sheet content bounds, followed by `take()`.
//! 2. Resizing the modal `SceneContent` (simulating a detent drag / container resize) reports
//!    the updated live bounds to `exact_session_set_modal_bounds` and triggers `take()`.
//! 3. Repeating layout at the same bounds is a P1 no-op (no duplicate FFI call).
//! 4. `.fullScreen` modals do NOT call `exact_session_set_modal_bounds`.
//! 5. Dismissing the modal clears `modals.reportedBounds` so re-presenting reports fresh bounds.
//! 6. Paired W1 negative controls (disabling `scheduleModalBoundsSync()` and disabling
//!    `sceneContentDidLayoutHook(host, self)` in `SceneContent.layoutSubviews`) MUST fail.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use exact_apple_tool::simulator::Simulator;
use exact_apple_tool::Failure;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

const MODAL_BOUNDS_HARNESS: &str = concat!(
    include_str!("../../../swift/FitSheet.swift"),
    "\n",
    include_str!("../../../swift/AutomationList.swift"),
    "\nfunc isSceneContentPublisher(_ view: UIView) -> Bool { view is SceneContent }\n",
    include_str!("../../../swift/SplitHost.swift"),
    "\n",
    include_str!("InspectorPaintHarness.swift"),
    "\n",
    include_str!("InspectorTransfer.swift"),
    "\n",
    include_str!("ModalBoundsHarness.swift"),
    "\n",
    include_str!("ModalBoundsAnimator.swift"),
    "\n",
    include_str!("BarRefreshProbe.swift")
);

fn build_probe_app(
    dir: &Path,
    tag: &str,
    files: &[&Path],
) -> exact_apple_tool::Result<exact_apple_tool::build::Product> {
    let bundle = dir.join(format!("ModalBoundsProbe-{tag}.app"));
    fs::create_dir_all(&bundle).map_err(|e| e.to_string())?;
    let id = format!("org.exact.modal-bounds-probe.{tag}");
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>ModalBoundsProbe</string>
<key>CFBundleIdentifier</key><string>{id}</string>
<key>CFBundleName</key><string>ModalBoundsProbe</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>MinimumOSVersion</key><string>17.0</string><key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UILaunchScreen</key><dict/>
<key>UIApplicationSceneManifest</key><dict>
  <key>UIApplicationSupportsMultipleScenes</key><false/>
  <key>UISceneConfigurations</key><dict>
    <key>UIWindowSceneSessionRoleApplication</key><array><dict>
      <key>UISceneConfigurationName</key><string>Exact</string>
      <key>UISceneClassName</key><string>UIWindowScene</string>
      <key>UISceneDelegateClassName</key><string>ModalBoundsProbe.SceneDelegate</string>
    </dict></array>
  </dict>
</dict>
</dict></plist>"#
    );
    fs::write(bundle.join("Info.plist"), plist).map_err(|e| e.to_string())?;
    let executable = bundle.join("ModalBoundsProbe");
    let sdk = exact_apple_tool::sdk_tool(
        "xcrun",
        &exact_apple_tool::strings(&["--sdk", "iphonesimulator", "--show-sdk-path"]),
    )?;
    let triple = if cfg!(target_arch = "aarch64") {
        "arm64-apple-ios17.0-simulator"
    } else {
        "x86_64-apple-ios17.0-simulator"
    };
    let mut args = exact_apple_tool::strings(&[
        "swiftc",
        "-parse-as-library",
        "-sdk",
        &sdk,
        "-target",
        triple,
        "-swift-version",
        "5",
        "-D",
        "NAVIGATION",
        "-module-name",
        "ModalBoundsProbe",
    ]);
    for f in files {
        args.push(f.display().to_string());
    }
    args.extend(["-o".into(), executable.display().to_string()]);
    exact_apple_tool::run_swift(&args, dir)?;
    exact_apple_tool::run(
        "/usr/bin/codesign",
        &exact_apple_tool::strings(&["--force", "--sign", "-", &bundle.display().to_string()]),
    )?;
    Ok(exact_apple_tool::build::Product {
        bundle,
        executable,
        identifier: id,
        executable_bytes: 0,
        bundle_bytes: 0,
        ledger: Default::default(),
    })
}

enum ProbeDevice {
    Pinned(Simulator),
    Ephemeral(String),
}

pub(super) struct ModalBoundsSim(Option<ProbeDevice>);

impl Drop for ModalBoundsSim {
    fn drop(&mut self) {
        if let Some(ProbeDevice::Ephemeral(udid)) = self.0.take() {
            let _ = Command::new("xcrun")
                .args(["simctl", "shutdown", &udid])
                .output();
            let _ = Command::new("xcrun")
                .args(["simctl", "delete", &udid])
                .output();
        }
    }
}

impl ModalBoundsSim {
    pub(super) fn acquire(name: &str) -> exact_apple_tool::Result<Self> {
        match Simulator::named(name) {
            Ok(sim) => Ok(Self(Some(ProbeDevice::Pinned(sim)))),
            Err(Failure::Environment(_)) => Self::create_ephemeral(name),
            Err(other) => Err(other),
        }
    }

    fn create_ephemeral(name: &str) -> exact_apple_tool::Result<Self> {
        let out = Command::new("xcrun")
            .args(["simctl", "list", "runtimes", "-j"])
            .output()
            .map_err(|e| format!("list runtimes: {e}"))?;
        let json: serde_json::Value =
            serde_json::from_slice(&out.stdout).map_err(|e| format!("parse runtimes: {e}"))?;
        let mut runtimes: Vec<&serde_json::Value> = json["runtimes"]
            .as_array()
            .ok_or("missing runtimes")?
            .iter()
            .filter(|r| {
                r["isAvailable"].as_bool() == Some(true)
                    && r["identifier"]
                        .as_str()
                        .is_some_and(|id| id.contains(".SimRuntime.iOS-"))
            })
            .collect();
        runtimes.sort_by(|a, b| {
            let id_a = a["identifier"].as_str().unwrap_or("");
            let id_b = b["identifier"].as_str().unwrap_or("");
            id_a.matches('-')
                .count()
                .cmp(&id_b.matches('-').count())
                .then_with(|| id_b.cmp(id_a))
        });
        let runtime = runtimes
            .first()
            .ok_or("no available iOS simulator runtime")?;
        let runtime_id = runtime["identifier"].as_str().ok_or("missing runtime id")?;
        let device_type = runtime["supportedDeviceTypes"]
            .as_array()
            .and_then(|arr| {
                arr.iter()
                    .find(|d| {
                        d["identifier"]
                            .as_str()
                            .is_some_and(|id| id.contains("iPhone"))
                    })
                    .and_then(|d| d["identifier"].as_str())
            })
            .ok_or("no iPhone device type for runtime")?;
        let created = Command::new("xcrun")
            .args(["simctl", "create", name, device_type, runtime_id])
            .output()
            .map_err(|e| format!("simctl create: {e}"))?;
        if !created.status.success() {
            return Err(format!(
                "simctl create failed: {}",
                String::from_utf8_lossy(&created.stderr)
            )
            .into());
        }
        let udid = String::from_utf8_lossy(&created.stdout).trim().to_owned();
        let sim = Self(Some(ProbeDevice::Ephemeral(udid.clone())));
        let _ = Command::new("xcrun")
            .args(["simctl", "boot", &udid])
            .status();
        let status = Command::new("xcrun")
            .args(["simctl", "bootstatus", &udid, "-b"])
            .status()
            .map_err(|e| format!("bootstatus: {e}"))?;
        if !status.success() {
            return Err("ephemeral simulator failed to boot".into());
        }
        Ok(sim)
    }

    pub(super) fn delete(mut self) -> exact_apple_tool::Result<()> {
        match self.0.take() {
            Some(ProbeDevice::Pinned(mut device)) => device.delete(),
            Some(ProbeDevice::Ephemeral(udid)) => {
                let _ = Command::new("xcrun")
                    .args(["simctl", "shutdown", &udid])
                    .output();
                let del = Command::new("xcrun")
                    .args(["simctl", "delete", &udid])
                    .output()
                    .map_err(|e| format!("simctl delete: {e}"))?;
                if !del.status.success() {
                    return Err(format!(
                        "simctl delete failed: {}",
                        String::from_utf8_lossy(&del.stderr)
                    )
                    .into());
                }
                Ok(())
            }
            None => Ok(()),
        }
    }
}

pub(super) fn run_probe_record(
    device: &mut ModalBoundsSim,
    product: &exact_apple_tool::build::Product,
    record: &str,
    args: &[&str],
) -> exact_apple_tool::Result<Vec<String>> {
    match device.0.as_mut().expect("simulator active") {
        ProbeDevice::Pinned(sim) => {
            sim.install(product)?;
            let _ = fs::remove_file(sim.documents(product)?.join(record));
            let pid = sim.start(product, args)?;
            let out = sim.tree(product, record, pid);
            sim.stop(pid)?;
            let failures = out?["failures"]
                .as_array()
                .ok_or("missing failures array")?
                .iter()
                .map(|v| v.as_str().unwrap_or_default().to_owned())
                .collect();
            Ok(failures)
        }
        ProbeDevice::Ephemeral(udid) => {
            let inst = Command::new("xcrun")
                .args([
                    "simctl",
                    "install",
                    udid,
                    &product.bundle.display().to_string(),
                ])
                .output()
                .map_err(|e| format!("simctl install: {e}"))?;
            if !inst.status.success() {
                return Err(format!(
                    "simctl install failed: {}",
                    String::from_utf8_lossy(&inst.stderr)
                )
                .into());
            }
            let data_out = Command::new("xcrun")
                .args([
                    "simctl",
                    "get_app_container",
                    udid,
                    &product.identifier,
                    "data",
                ])
                .output()
                .map_err(|e| format!("get_app_container: {e}"))?;
            let docs =
                PathBuf::from(String::from_utf8_lossy(&data_out.stdout).trim()).join("Documents");
            let report_path = docs.join(record);
            let _ = fs::remove_file(&report_path);
            let stderr_path = docs.join(format!("{record}.stderr"));
            let _ = fs::remove_file(&stderr_path);
            let mut launch = Command::new("xcrun");
            launch.args([
                "simctl",
                "launch",
                &format!("--stderr={}", stderr_path.display()),
                udid,
                &product.identifier,
            ]);
            launch.args(args);
            let launched = launch.output().map_err(|e| format!("simctl launch: {e}"))?;
            if !launched.status.success() {
                return Err(format!(
                    "simctl launch failed: {}",
                    String::from_utf8_lossy(&launched.stderr)
                )
                .into());
            }
            let deadline = Instant::now() + Duration::from_secs(30);
            let content = loop {
                if let Ok(bytes) = fs::read(&report_path) {
                    if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                        break Ok(val);
                    }
                }
                if Instant::now() >= deadline {
                    let log = fs::read_to_string(&stderr_path).unwrap_or_default();
                    break Err(Failure::Internal(format!(
                        "timed out waiting for {record} in {} (stderr: {log})",
                        docs.display()
                    )));
                }
                std::thread::sleep(Duration::from_millis(50));
            };
            let _ = Command::new("xcrun")
                .args(["simctl", "terminate", udid, &product.identifier])
                .output();
            let failures = content?["failures"]
                .as_array()
                .ok_or("missing failures array")?
                .iter()
                .map(|v| v.as_str().unwrap_or_default().to_owned())
                .collect();
            Ok(failures)
        }
    }
}

fn run_probe(
    device: &mut ModalBoundsSim,
    product: &exact_apple_tool::build::Product,
    args: &[&str],
) -> exact_apple_tool::Result<Vec<String>> {
    run_probe_record(device, product, "modal-sheet-bounds.json", args)
}

#[test]
#[ignore = "creates and deletes its own simulator; verifies modal sheet bounds sync and W1 seeds"]
fn modal_page_sheet_reports_container_bounds_across_presentation_and_detent_resize(
) -> exact_apple_tool::Result<()> {
    let swift_dir = repo_root().join("apple/swift");
    let applier_src = fs::read_to_string(swift_dir.join("Applier.swift")).unwrap();
    let nav_src = fs::read_to_string(swift_dir.join("Navigation.swift")).unwrap();
    let modal_src = fs::read_to_string(swift_dir.join("ModalPresent.swift")).unwrap();
    let app_src = fs::read_to_string(swift_dir.join("App.swift")).unwrap();
    let anim_helpers_src = super::applier_helpers::extract_applier_animation_helpers(&applier_src);
    let depart_methods_src =
        super::applier_helpers::extract_applier_departing_methods(&applier_src);
    let scene_content_src = super::applier_helpers::extract_scene_content(&app_src);

    let tmp = tempfile::tempdir().unwrap();
    let anim_path = tmp.path().join("AnimHelpers.swift");
    let depart_path = tmp.path().join("DepartingMethods.swift");
    let nav_path = tmp.path().join("Navigation.swift");
    let modal_path = tmp.path().join("ModalPresent.swift");
    let content_path = tmp.path().join("SceneContent.swift");
    let harness_path = tmp.path().join("Harness.swift");

    fs::write(&anim_path, &anim_helpers_src).unwrap();
    fs::write(&depart_path, &depart_methods_src).unwrap();
    fs::write(&nav_path, &nav_src).unwrap();
    fs::write(&modal_path, &modal_src).unwrap();
    fs::write(&content_path, &scene_content_src).unwrap();
    let identifiers = fs::read_to_string(swift_dir.join("TestIdentifiers.swift")).unwrap();
    let start = identifiers
        .find("func accessibilityContainerView(")
        .unwrap();
    let lookup = identifiers[start..].split_once("\n}").unwrap().0;
    let inspector = fs::read_to_string(swift_dir.join("Inspector.swift")).unwrap();
    let paint = fs::read_to_string(swift_dir.join("InspectorPaint.swift")).unwrap();
    let inspector = format!("@MainActor\n{lookup}\n}}\n{inspector}\n{paint}");
    fs::write(
        &harness_path,
        format!("{MODAL_BOUNDS_HARNESS}\n{inspector}"),
    )
    .unwrap();

    let control = build_probe_app(
        tmp.path(),
        "control",
        &[
            &anim_path,
            &depart_path,
            &nav_path,
            &modal_path,
            &content_path,
            &harness_path,
        ],
    )?;

    let collapse_seed = |name: &str, from: &str, to: &str| {
        let seed = inspector.replace(from, to);
        assert_ne!(seed, inspector);
        let path = tmp.path().join("CollapseSeed.swift");
        fs::write(&path, format!("{MODAL_BOUNDS_HARNESS}\n{seed}")).unwrap();
        build_probe_app(
            tmp.path(),
            name,
            &[
                &anim_path,
                &depart_path,
                &nav_path,
                &modal_path,
                &content_path,
                &path,
            ],
        )
    };
    let gap_seed = collapse_seed(
        "gap-seed",
        "frames[0].maxX == frames[1].minX",
        "frames[0].maxX <= frames[1].minX",
    )?;
    let teardown_seed = collapse_seed(
        "teardown-seed",
        "clear()\n      releaseSidebar()",
        "releaseSidebar()",
    )?;
    let fill_seed = collapse_seed(
        "fill-seed",
        "let flags = row?.implicit_backgrounds ?? 0",
        "let flags: UInt32 = 0",
    )?;
    let band_seed = collapse_seed(
        "band-seed",
        "color = UIColor(cgColor: fill)",
        "color = .systemBackground",
    )?;
    let release_seed = collapse_seed(
        "release-seed",
        "refreshInspectorPaint(host, panel, nil)",
        "()",
    )?;
    let opaque_seed = collapse_seed(
        "opaque-seed",
        "content.backgroundColor = .clear",
        "content.backgroundColor = .systemBackground",
    )?;
    let clear_seed = collapse_seed(
        "clear-seed",
        "saved.content.backgroundColor = saved.color",
        "saved.content.backgroundColor = .clear",
    )?;
    let flat_seed = collapse_seed("flat-seed", "return [panel] + content", "return content")?;
    // UIKit can pick the same fallback stack when the compact assignment is omitted.
    let compact_seed = collapse_seed(
        "compact-seed",
        "setViewController(detail, for: .compact)",
        "setViewController(UINavigationController(), for: .compact)",
    )?;
    let back_seed = collapse_seed(
        "back-seed",
        "clear()\n    return proposed",
        "if let entry { host?.postBack(entry.outlet) }\n    clear()\n    return proposed",
    )?;
    let late_seed = collapse_seed(
        "late-seed",
        "clear()\n    return proposed",
        "return proposed",
    )?;

    // W1 seed 1: disabling `scheduleModalBoundsSync()` body MUST fail presentation bounds check.
    let present_seed_src = nav_src.replacen(
        "  func scheduleModalBoundsSync() {\n",
        "  func scheduleModalBoundsSync() {\n    return\n",
        1,
    );
    assert_ne!(present_seed_src, nav_src);
    let present_seed_path = tmp.path().join("NavigationSeed.swift");
    fs::write(&present_seed_path, &present_seed_src).unwrap();
    let present_seed = build_probe_app(
        tmp.path(),
        "present-seed",
        &[
            &anim_path,
            &depart_path,
            &present_seed_path,
            &modal_path,
            &content_path,
            &harness_path,
        ],
    )?;

    // W1 seed 2: disabling `sceneContentDidLayoutHook(host, self)` in `SceneContent.layoutSubviews`
    // MUST fail live detent/container resize check.
    let layout_seed_src = scene_content_src.replace("sceneContentDidLayoutHook(host, self)", "()");
    assert_ne!(layout_seed_src, scene_content_src);
    let layout_seed_path = tmp.path().join("SceneContentSeed.swift");
    fs::write(&layout_seed_path, &layout_seed_src).unwrap();
    let layout_seed = build_probe_app(
        tmp.path(),
        "layout-seed",
        &[
            &anim_path,
            &depart_path,
            &nav_path,
            &modal_path,
            &layout_seed_path,
            &harness_path,
        ],
    )?;

    // Exercise the original unanimated installation without modifying the shipping host.
    let push_seed_src = nav_src.replace(
        "nav.pushViewController(destination, animated: true)",
        "nav.pushViewController(destination, animated: false)",
    );
    assert_ne!(push_seed_src, nav_src);
    let push_path = tmp.path().join("PushSeed.swift");
    fs::write(&push_path, push_seed_src).unwrap();
    let push_seed = build_probe_app(
        tmp.path(),
        "push-seed",
        &[
            &anim_path,
            &depart_path,
            &push_path,
            &modal_path,
            &content_path,
            &harness_path,
        ],
    )?;

    // W1 seed: forcing unanimated pop MUST fail main and modal pop animation checks.
    let pop_seed_src = nav_src.replace(
        "nav.popViewController(animated: !UIAccessibility.isReduceMotionEnabled)",
        "nav.popViewController(animated: false)",
    );
    assert_ne!(pop_seed_src, nav_src);
    let pop_path = tmp.path().join("PopSeed.swift");
    fs::write(&pop_path, pop_seed_src).unwrap();
    let pop_seed = build_probe_app(
        tmp.path(),
        "pop-seed",
        &[
            &anim_path,
            &depart_path,
            &pop_path,
            &modal_path,
            &content_path,
            &harness_path,
        ],
    )?;

    // W1 seed: disabling interactivePopGestureRecognizer MUST fail the swipe-back check.
    let swipe_seed_src = nav_src.replacen(
        "        navigation[outlet] = nav\n      }\n",
        "        navigation[outlet] = nav\n        nav.interactivePopGestureRecognizer?.isEnabled = false\n      }\n",
        1,
    );
    assert_ne!(swipe_seed_src, nav_src);
    let swipe_path = tmp.path().join("SwipeSeed.swift");
    fs::write(&swipe_path, swipe_seed_src).unwrap();
    let swipe_seed = build_probe_app(
        tmp.path(),
        "swipe-seed",
        &[
            &anim_path,
            &depart_path,
            &swipe_path,
            &modal_path,
            &content_path,
            &harness_path,
        ],
    )?;

    // W1 seed: disabling interactive swipe deferral MUST fail mid-drag overwrite check.
    let interactive_seed_src = nav_src.replacen(
        "if let coordinator = nav.transitionCoordinator, isInteractiveTransition(coordinator) {",
        "if false, let coordinator = nav.transitionCoordinator, isInteractiveTransition(coordinator) {",
        1,
    );
    assert_ne!(interactive_seed_src, nav_src);
    let interactive_path = tmp.path().join("InteractiveSeed.swift");
    fs::write(&interactive_path, interactive_seed_src).unwrap();
    let interactive_seed = build_probe_app(
        tmp.path(),
        "interactive-seed",
        &[
            &anim_path,
            &depart_path,
            &interactive_path,
            &modal_path,
            &content_path,
            &harness_path,
        ],
    )?;

    // W1 seed: reverting animated modal present/dismiss to animated: false and eager
    // setViewControllers([]) MUST fail animated modal presentation, dismissal, and root retention.
    let modal_anim_step1 = modal_src.replacen(
        "host.present(modal, animated: shouldAnimate)",
        "host.present(modal, animated: false)",
        1,
    );
    assert_ne!(
        modal_anim_step1, modal_src,
        "modal_anim_seed present anchor must match ModalPresent.swift"
    );
    let modal_anim_seed_src = modal_anim_step1.replacen(
        "    if !animate { beforeSyncDismiss?() }\n    // Its presenter dismisses the group with every controller above it. Asked of the group\n    // while it presents another, UIKit would dismiss only that one and leave the group.\n    withAnimationsEnabled(animate) {\n      presenter.dismiss(animated: animate) { finishOnce() }\n    }",
        "    beforeSyncDismiss?()\n    presenter.dismiss(animated: false) { finishOnce() }",
        1,
    );
    assert_ne!(
        modal_anim_seed_src, modal_anim_step1,
        "modal_anim_seed dismiss anchor must match ModalPresent.swift"
    );
    let modal_anim_path = tmp.path().join("ModalAnimSeed.swift");
    fs::write(&modal_anim_path, &modal_anim_seed_src).unwrap();
    let modal_anim_seed = build_probe_app(
        tmp.path(),
        "modal-anim-seed",
        &[
            &anim_path,
            &depart_path,
            &nav_path,
            &modal_anim_path,
            &content_path,
            &harness_path,
        ],
    )?;

    // W1 seed: reverting isInteractiveTransition to coordinator.isInteractive MUST fail post-lift checks.
    let post_lift_seed_src = nav_src.replacen(
        "return coordinator.isInteractive || coordinator.initiallyInteractive",
        "return coordinator.isInteractive",
        1,
    );
    assert_ne!(post_lift_seed_src, nav_src);
    let post_lift_path = tmp.path().join("PostLiftSeed.swift");
    fs::write(&post_lift_path, post_lift_seed_src).unwrap();
    let post_lift_seed = build_probe_app(
        tmp.path(),
        "post-lift-seed",
        &[
            &anim_path,
            &depart_path,
            &post_lift_path,
            &modal_path,
            &content_path,
            &harness_path,
        ],
    )?;

    let bar_seed = |name: &str, conditions: &[&str]| {
        let mut source = nav_src.clone();
        for &condition in conditions {
            assert_eq!(source.matches(condition).count(), 1, "{condition}");
            source = source.replace(condition, "false");
        }
        let path = tmp.path().join("BarSeed.swift");
        fs::write(&path, source).unwrap();
        build_probe_app(
            tmp.path(),
            name,
            &[
                &anim_path,
                &depart_path,
                &path,
                &modal_path,
                &content_path,
                &harness_path,
            ],
        )
    };
    let bars_view_seed = bar_seed(
        "bars-view-seed",
        &["isRefreshControlHook(self, v) || UInt32(exactly: v.tag).map({ views[$0] === v }) == true"],
    )?;
    let bars_repeat_seed = bar_seed(
        "bars-repeat-seed",
        &[
            "$0.repeatCount >= .greatestFiniteMagnitude",
            "$0.repeatDuration >= .greatestFiniteMagnitude",
        ],
    )?;
    let bars_push_seed = bar_seed(
        "bars-push-seed",
        &["ignoringPushes && isPushing(nav.topViewController)"],
    )?;

    // W1 seeds on configureSheetDetents: dropping declaredInitial lookup or [.large, .medium]
    // reversal MUST fail detent_order check for its own distinct case.
    let modal_src = fs::read_to_string(&modal_path).unwrap();
    let declared_init_anchor = "var initial = overrideDetents == nil ? declaredInitial() : nil";
    assert_eq!(modal_src.matches(declared_init_anchor).count(), 1);
    let declared_init_seed_src = modal_src.replacen(
        declared_init_anchor,
        "var initial: UISheetPresentationController.Detent.Identifier? = nil",
        1,
    );
    let declared_init_path = tmp.path().join("DeclaredInitSeed.swift");
    fs::write(&declared_init_path, declared_init_seed_src).unwrap();
    let declared_init_seed = build_probe_app(
        tmp.path(),
        "declared-init-seed",
        &[
            &anim_path,
            &depart_path,
            &nav_path,
            &declared_init_path,
            &content_path,
            &harness_path,
        ],
    )?;

    let detent_order_seed_src = modal_src.replacen(
        "if detents.map(\\.identifier) == [.large, .medium] {",
        "if false && detents.map(\\.identifier) == [.large, .medium] {",
        1,
    );
    assert_ne!(detent_order_seed_src, modal_src);
    let detent_order_path = tmp.path().join("DetentOrderSeed.swift");
    fs::write(&detent_order_path, detent_order_seed_src).unwrap();
    let detent_order_seed = build_probe_app(
        tmp.path(),
        "detent-order-seed",
        &[
            &anim_path,
            &depart_path,
            &nav_path,
            &detent_order_path,
            &content_path,
            &harness_path,
        ],
    )?;

    let mut device =
        ModalBoundsSim::acquire(&format!("modal-sheet-bounds-{}", std::process::id()))?;
    let outcome = (|| -> exact_apple_tool::Result<()> {
        let collapse = run_probe(&mut device, &control, &["--only=collapse"])?;
        if collapse != ["requires iOS 26"] {
            assert!(
                collapse.is_empty(),
                "inspector collapse failures: {collapse:?}"
            );
            let gap = run_probe(&mut device, &gap_seed, &["--only=collapse"])?;
            assert!(
                gap.iter().any(|f| f == "split crossed hinge")
                    && gap.iter().any(|f| f == "empty detail crossed hinge"),
                "split across a physical gap escaped the inspector check: {gap:?}"
            );
            let teardown = run_probe(&mut device, &teardown_seed, &["--only=collapse"])?;
            assert!(
                teardown
                    .iter()
                    .any(|f| f == "teardown retained the inspector"),
                "{teardown:?}"
            );
            let fill = run_probe(&mut device, &fill_seed, &["--only=collapse"])?;
            assert!(
                fill.iter().any(|f| f == "opaque inspector defaults"),
                "{fill:?}"
            );
            let band = run_probe(&mut device, &band_seed, &["--only=collapse"])?;
            assert!(
                band.iter()
                    .any(|f| f == "sheet safe band lost default fill"),
                "{band:?}"
            );
            let release = run_probe(&mut device, &release_seed, &["--only=collapse"])?;
            assert!(
                release
                    .iter()
                    .any(|f| f == "sheet did not restore current fills"),
                "{release:?}"
            );
            let opaque = run_probe(&mut device, &opaque_seed, &["--only=collapse"])?;
            assert!(
                opaque
                    .iter()
                    .any(|f| f == "inspector masks column material"),
                "{opaque:?}"
            );
            let clear = run_probe(&mut device, &clear_seed, &["--only=collapse"])?;
            assert!(
                clear
                    .iter()
                    .any(|f| f == "sheet retained column transparency"),
                "{clear:?}"
            );
            let flat = run_probe(&mut device, &flat_seed, &["--only=collapse"])?;
            assert!(
                flat.iter().any(|f| f == "flat inspector automation"),
                "flat inspector escaped the automation check: {flat:?}"
            );
            let compact = run_probe(&mut device, &compact_seed, &["--only=collapse"])?;
            assert!(
                compact.iter().any(|f| f == "lost compact detail"),
                "unrelated compact stack escaped the handoff check: {compact:?}"
            );
            let back = run_probe(&mut device, &back_seed, &["--only=collapse"])?;
            assert!(
                back.iter().any(|f| f == "collapse posted Back"),
                "unexpected pop escaped the Back check: {back:?}"
            );
            let late = run_probe(&mut device, &late_seed, &["--only=collapse"])?;
            assert!(
                late.iter().any(|f| f == "late inspector release"),
                "late release escaped the inspector check: {late:?}"
            );
        }
        let push = run_probe(&mut device, &control, &["--only=push"])?;
        assert!(push.is_empty(), "push failures: {push:?}");
        let missing = run_probe(&mut device, &push_seed, &["--only=push"])?;
        assert!(
            missing
                .iter()
                .any(|f| f == "missing native push in the detail column"),
            "the split detail did not detect a disabled push: {missing:?}"
        );
        assert!(
            missing
                .iter()
                .any(|f| f == "missing native push between retained and new controllers"),
            "{missing:?}"
        );
        let missing = run_probe(&mut device, &pop_seed, &["--only=push"])?;
        assert!(
            missing
                .iter()
                .any(|f| f == "missing native pop in the detail column"),
            "the split detail did not detect a disabled pop: {missing:?}"
        );
        // The drag uses a synthetic presenter. Start the real sheet checks with a fresh root.
        let drag = run_probe(&mut device, &control, &["--only=sheet_drag"])?;
        assert!(drag.is_empty(), "sheet drag failures: {drag:?}");
        let interactive = run_probe(&mut device, &control, &["--only=interactive"])?;
        assert!(
            interactive.is_empty(),
            "interactive failures: {interactive:?}"
        );
        let overwritten_interactive =
            run_probe(&mut device, &interactive_seed, &["--only=interactive"])?;
        assert!(
            overwritten_interactive
                .iter()
                .any(|f| f.contains("interactive swipe-back overwritten mid-drag")),
            "W1 interactive seed must fail mid-drag overwrite check, got: {overwritten_interactive:?}"
        );
        let broken_post_lift = run_probe(&mut device, &post_lift_seed, &["--only=interactive"])?;
        assert!(
            broken_post_lift.iter().any(|f| f.contains("post-lift")),
            "W1 post-lift seed must fail post-lift checks, got: {broken_post_lift:?}"
        );
        let pop = run_probe(&mut device, &control, &["--only=pop"])?;
        assert!(pop.is_empty(), "pop failures: {pop:?}");
        let missing_modal_push = run_probe(&mut device, &push_seed, &["--only=pop"])?;
        assert!(
            missing_modal_push
                .iter()
                .any(|f| f.contains("missing modal native push")),
            "W1 push seed must fail modal push check, got: {missing_modal_push:?}"
        );
        let missing_pop = run_probe(&mut device, &pop_seed, &["--only=pop"])?;
        assert!(
            missing_pop.iter().any(|f| f.contains("missing native pop"))
                && missing_pop
                    .iter()
                    .any(|f| f.contains("missing modal native pop")),
            "W1 pop seed must fail main and modal pop checks, got: {missing_pop:?}"
        );
        let disabled_swipe = run_probe(&mut device, &swipe_seed, &["--only=pop"])?;
        assert!(
            disabled_swipe
                .iter()
                .any(|f| f.contains("interactivePopGestureRecognizer disabled")),
            "W1 swipe seed must fail interactivePopGestureRecognizer check, got: {disabled_swipe:?}"
        );
        let failures = run_probe(&mut device, &control, &[])?;
        assert!(
            failures.is_empty(),
            "control modal sheet bounds probe failed: {failures:?}"
        );

        let present_failures = run_probe(&mut device, &present_seed, &["--only=present"])?;
        assert!(
            present_failures
                .iter()
                .any(|f| f.contains("presenting a sheet must report modal container bounds")),
            "W1 present seed must fail presentation bounds check, got: {present_failures:?}"
        );

        let layout_failures = run_probe(&mut device, &layout_seed, &["--only=detent_layout"])?;
        assert!(
            layout_failures.iter().any(|f| {
                f.contains("SceneContent.layoutSubviews resize must propagate updated modal bounds")
            }),
            "W1 layout seed must fail detent/container resize check, got: {layout_failures:?}"
        );

        let modal_anim_failures =
            run_probe(&mut device, &modal_anim_seed, &["--only=animated_modal"])?;
        assert!(
            modal_anim_failures
                .iter()
                .any(|f| f.contains("missing animated modal sheet presentation")),
            "W1 modal animation seed must fail animated presentation check, got: {modal_anim_failures:?}"
        );
        assert!(
            modal_anim_failures
                .iter()
                .any(|f| f.contains("missing animated modal sheet dismissal")),
            "W1 modal animation seed must fail animated dismissal check, got: {modal_anim_failures:?}"
        );
        assert!(
            modal_anim_failures
                .iter()
                .any(|f| f.contains("modal root controller must stay attached while dismissing")),
            "W1 modal animation seed must fail root-retention-during-dismiss check, got: {modal_anim_failures:?}"
        );

        let spinner = "a control or standing spinner in the bar blocked publication";
        for (seed_app, expected) in [
            (&bars_view_seed, spinner),
            (&bars_repeat_seed, spinner),
            (&bars_push_seed, "push held the next scene for the bar"),
        ] {
            let failures = run_probe(&mut device, seed_app, &["--only=bar_refresh"])?;
            assert!(
                failures.iter().any(|f| f == expected),
                "expected {expected:?}, got {failures:?}"
            );
        }

        let declared_init_failures =
            run_probe(&mut device, &declared_init_seed, &["--only=detent_order"])?;
        assert!(
            declared_init_failures
                .iter()
                .any(|f| f.contains("the first declared detent opens the sheet")),
            "W1 declaredInitial seed must fail declared opening check, got: {declared_init_failures:?}"
        );

        let detent_order_failures =
            run_probe(&mut device, &detent_order_seed, &["--only=detent_order"])?;
        assert!(
            detent_order_failures
                .iter()
                .any(|f| f.contains("descending override reverses to ascending detents")),
            "W1 detent order seed must fail descending override check, got: {detent_order_failures:?}"
        );
        Ok(())
    })();
    let deleted = device.delete();
    outcome?;
    deleted
}
