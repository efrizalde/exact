#![cfg(target_os = "macos")]

//! Automated iOS Simulator regression tests for modal sheet and DialogHost animation
//! lifecycle, race safety, departing-layer retention, and retried modal Back guards.
//!
//! Compiles production `Navigation.swift`, `ModalPresent.swift`, `Dialogs.swift`, and extracted
//! production helpers from `Applier.swift` / `App.swift` into real `UIWindowScene` probe apps on
//! an ephemeral owned simulator (always deleted on exit) and verifies with paired W1 seeds:
//! 1. Unified `shouldAnimateTransition` gating (window, visibility, wholeOrInitial, synchronous
//!    `animatePush: false`).
//! 2. Rapid present-then-dismiss mid-presentation (`isBeingPresented == true`) on BOTH
//!    `ModalChain` and `DialogHost` (single and cascading) without zombie controllers or deadlock.
//! 3. Cancelled interactive modal dismissal (`isBeingDismissed == true` -> `cancel()`) while
//!    retired on `ModalChain` without leaving an untracked zombie modal on screen.
//! 4. Retried modal presentation (`presentWaitingModals`) applies `#if BACK_GUARDS` back actions
//!    and pop guards to the newly registered modal stack.
//! 5. Departing `DialogHost` sheet content retention under `#if !NAVIGATION && ALERTS` keeps
//!    child views and layers mounted during animated dismissal and cleans them up on completion,
//!    while excluding `.alert` and synchronous dismissals.
//! 6. `DialogHost.close` cancels `pendingShows`, toggle (`case 6:`) during `isBeingDismissed`
//!    reopens cleanly, and `requestClose` / `acknowledge` ignore `isBeingDismissed` during
//!    cascading animated dismissals.
//! 7. `DialogHost.close(id)` followed by `refresh()` retiring `id` during `isBeingPresented`
//!    still dismisses `id` cleanly (no permanent zombie) and `owner()` skips dismissing dialogs.
//! 8. `modalPresenter()` never walks onto modals waiting in `modals.retiring` (e.g. while a child
//!    VC dismisses) so replacement modals never present on top of a retiring modal.

#[path = "navigation/applier_helpers.rs"]
mod applier_helpers;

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

const MODAL_RACES_HARNESS: &str = include_str!("navigation/ModalRacesHarness.swift");
const DIALOG_RACES_HARNESS: &str = include_str!("alerts/DialogRacesHarness.swift");
const CROSS_PRESENTER_HARNESS: &str = include_str!("navigation/CrossPresenterHarness.swift");

fn build_probe_app(
    dir: &Path,
    tag: &str,
    module_name: &str,
    defines: &[&str],
    files: &[&Path],
) -> exact_apple_tool::Result<exact_apple_tool::build::Product> {
    let bundle = dir.join(format!("{module_name}-{tag}.app"));
    fs::create_dir_all(&bundle).map_err(|e| e.to_string())?;
    let id = format!("org.exact.modal-dialog-anim.{tag}");
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>{module_name}</string>
<key>CFBundleIdentifier</key><string>{id}</string>
<key>CFBundleName</key><string>{module_name}</string>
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
      <key>UISceneDelegateClassName</key><string>{module_name}.SceneDelegate</string>
    </dict></array>
  </dict>
</dict>
</dict></plist>"#
    );
    fs::write(bundle.join("Info.plist"), plist).map_err(|e| e.to_string())?;
    let executable = bundle.join(module_name);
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
        "-module-name",
        module_name,
    ]);
    for d in defines {
        args.push("-D".into());
        args.push((*d).into());
    }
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

struct TestSim(Option<TestSimInner>);

enum TestSimInner {
    Pinned(Simulator),
    Ephemeral(String),
}

impl Drop for TestSim {
    fn drop(&mut self) {
        if let Some(TestSimInner::Ephemeral(udid)) = self.0.take() {
            let _ = Command::new("xcrun")
                .args(["simctl", "shutdown", &udid])
                .output();
            let _ = Command::new("xcrun")
                .args(["simctl", "delete", &udid])
                .output();
        }
    }
}

impl TestSim {
    fn acquire(name: &str) -> exact_apple_tool::Result<Self> {
        match Simulator::named(name) {
            Ok(sim) => Ok(Self(Some(TestSimInner::Pinned(sim)))),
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
            let base_a = id_a.matches('-').count();
            let base_b = id_b.matches('-').count();
            base_a.cmp(&base_b).then_with(|| id_b.cmp(id_a))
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
        let sim = Self(Some(TestSimInner::Ephemeral(udid.clone())));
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

    fn run_probe_with_stderr(
        udid: &str,
        docs: &Path,
        product: &exact_apple_tool::build::Product,
        record: &str,
        args: &[&str],
    ) -> exact_apple_tool::Result<(Vec<String>, String)> {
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
                break Err(exact_apple_tool::Failure::Internal(format!(
                    "timed out waiting for {record} in {} (stderr: {log})",
                    docs.display()
                )));
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let _ = Command::new("xcrun")
            .args(["simctl", "terminate", udid, &product.identifier])
            .output();
        let stderr_log = fs::read_to_string(&stderr_path).unwrap_or_default();
        let failures = content?["failures"]
            .as_array()
            .ok_or("missing failures array")?
            .iter()
            .map(|v| v.as_str().unwrap_or_default().to_owned())
            .collect();
        Ok((failures, stderr_log))
    }

    fn run_probe(
        &mut self,
        product: &exact_apple_tool::build::Product,
        record: &str,
        args: &[&str],
    ) -> exact_apple_tool::Result<(Vec<String>, String)> {
        match self.0.as_mut().expect("simulator active") {
            TestSimInner::Pinned(device) => {
                device.install(product)?;
                let docs = device.documents(product)?;
                Self::run_probe_with_stderr(&device.id, &docs, product, record, args)
            }
            TestSimInner::Ephemeral(udid) => {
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
                let docs = PathBuf::from(String::from_utf8_lossy(&data_out.stdout).trim())
                    .join("Documents");
                Self::run_probe_with_stderr(udid, &docs, product, record, args)
            }
        }
    }

    fn delete(mut self) -> exact_apple_tool::Result<()> {
        match self.0.take() {
            Some(TestSimInner::Pinned(mut device)) => device.delete(),
            Some(TestSimInner::Ephemeral(udid)) => {
                let _ = Command::new("xcrun")
                    .args(["simctl", "shutdown", &udid])
                    .output();
                let out = Command::new("xcrun")
                    .args(["simctl", "delete", &udid])
                    .output()
                    .map_err(|e| format!("simctl delete: {e}"))?;
                if !out.status.success() {
                    return Err(format!(
                        "simctl delete failed: {}",
                        String::from_utf8_lossy(&out.stderr)
                    )
                    .into());
                }
                Ok(())
            }
            None => Ok(()),
        }
    }
}

fn run_probe(
    device: &mut TestSim,
    product: &exact_apple_tool::build::Product,
    record: &str,
    args: &[&str],
) -> exact_apple_tool::Result<(Vec<String>, String)> {
    device.run_probe(product, record, args)
}

#[test]
#[ignore = "creates and deletes its own simulator; verifies modal/dialog race fixes, departing dialog retention, retried modal Back guards, and W1 seeds"]
fn modal_and_dialog_animation_races_retention_and_back_guards() -> exact_apple_tool::Result<()> {
    let swift_dir = repo_root().join("apple/swift");
    let applier_src = fs::read_to_string(swift_dir.join("Applier.swift")).unwrap();
    let nav_src = fs::read_to_string(swift_dir.join("Navigation.swift")).unwrap();
    let modal_src = fs::read_to_string(swift_dir.join("ModalPresent.swift")).unwrap();
    let dialogs_src = fs::read_to_string(swift_dir.join("Dialogs.swift")).unwrap();
    let app_src = fs::read_to_string(swift_dir.join("App.swift")).unwrap();

    let anim_helpers_src = applier_helpers::extract_applier_animation_helpers(&applier_src);
    let departing_methods_src = applier_helpers::extract_applier_departing_methods(&applier_src);
    let scene_content_src = applier_helpers::extract_scene_content(&app_src);

    let tmp = tempfile::tempdir().unwrap();
    let anim_path = tmp.path().join("AnimHelpers.swift");
    let depart_path = tmp.path().join("DepartingMethods.swift");
    let nav_path = tmp.path().join("Navigation.swift");
    let modal_path = tmp.path().join("ModalPresent.swift");
    let dialogs_path = tmp.path().join("Dialogs.swift");
    let content_path = tmp.path().join("SceneContent.swift");
    let modal_harness_path = tmp.path().join("ModalRacesHarness.swift");
    let dialog_harness_path = tmp.path().join("DialogRacesHarness.swift");
    let cross_harness_path = tmp.path().join("CrossPresenterHarness.swift");

    fs::write(&anim_path, &anim_helpers_src).unwrap();
    fs::write(&depart_path, &departing_methods_src).unwrap();
    fs::write(&nav_path, &nav_src).unwrap();
    fs::write(&modal_path, &modal_src).unwrap();
    fs::write(&dialogs_path, &dialogs_src).unwrap();
    fs::write(&content_path, &scene_content_src).unwrap();
    fs::write(&modal_harness_path, MODAL_RACES_HARNESS).unwrap();
    fs::write(&dialog_harness_path, DIALOG_RACES_HARNESS).unwrap();
    fs::write(&cross_harness_path, CROSS_PRESENTER_HARNESS).unwrap();

    // Control probes: Modal (#if NAVIGATION && BACK_GUARDS), Dialog (#if !NAVIGATION && ALERTS && DIALOG_COMMANDS),
    // and CrossPresenter (#if NAVIGATION && ALERTS && DIALOG_COMMANDS).
    let modal_control = build_probe_app(
        tmp.path(),
        "modal-control",
        "ModalRacesProbe",
        &["NAVIGATION", "BACK_GUARDS"],
        &[
            &anim_path,
            &nav_path,
            &modal_path,
            &content_path,
            &swift_dir.join("GestureScroll.swift"),
            &modal_harness_path,
        ],
    )?;
    let dialog_control = build_probe_app(
        tmp.path(),
        "dialog-control",
        "DialogRacesProbe",
        &["ALERTS", "DIALOG_COMMANDS"],
        &[
            &anim_path,
            &depart_path,
            &dialogs_path,
            &dialog_harness_path,
        ],
    )?;
    let cross_control = build_probe_app(
        tmp.path(),
        "cross-control",
        "CrossPresenterProbe",
        &["NAVIGATION", "ALERTS", "DIALOG_COMMANDS"],
        &[
            &anim_path,
            &depart_path,
            &nav_path,
            &modal_path,
            &dialogs_path,
            &content_path,
            &cross_harness_path,
        ],
    )?;

    let build_modal_seed = |tag: &str,
                            nav_override: Option<&str>,
                            modal_override: Option<&str>|
     -> exact_apple_tool::Result<exact_apple_tool::build::Product> {
        let nav_file = if let Some(src) = nav_override {
            let p = tmp.path().join(format!("{tag}-nav.swift"));
            fs::write(&p, src).unwrap();
            p
        } else {
            nav_path.clone()
        };
        let modal_file = if let Some(src) = modal_override {
            let p = tmp.path().join(format!("{tag}-modal.swift"));
            fs::write(&p, src).unwrap();
            p
        } else {
            modal_path.clone()
        };
        build_probe_app(
            tmp.path(),
            tag,
            "ModalRacesProbe",
            &["NAVIGATION", "BACK_GUARDS"],
            &[
                &anim_path,
                &nav_file,
                &modal_file,
                &content_path,
                &swift_dir.join("GestureScroll.swift"),
                &modal_harness_path,
            ],
        )
    };
    let build_dialog_seed = |tag: &str,
                             dialogs_override: &str|
     -> exact_apple_tool::Result<exact_apple_tool::build::Product> {
        let p = tmp.path().join(format!("{tag}-dialogs.swift"));
        fs::write(&p, dialogs_override).unwrap();
        build_probe_app(
            tmp.path(),
            tag,
            "DialogRacesProbe",
            &["ALERTS", "DIALOG_COMMANDS"],
            &[&anim_path, &depart_path, &p, &dialog_harness_path],
        )
    };
    let build_cross_seed = |tag: &str,
                            nav_override: Option<&str>,
                            modal_override: Option<&str>,
                            dialogs_override: Option<&str>|
     -> exact_apple_tool::Result<exact_apple_tool::build::Product> {
        let nav_file = if let Some(src) = nav_override {
            let p = tmp.path().join(format!("{tag}-nav.swift"));
            fs::write(&p, src).unwrap();
            p
        } else {
            nav_path.clone()
        };
        let modal_file = if let Some(src) = modal_override {
            let p = tmp.path().join(format!("{tag}-modal.swift"));
            fs::write(&p, src).unwrap();
            p
        } else {
            modal_path.clone()
        };
        let dialogs_file = if let Some(src) = dialogs_override {
            let p = tmp.path().join(format!("{tag}-dialogs.swift"));
            fs::write(&p, src).unwrap();
            p
        } else {
            dialogs_path.clone()
        };
        build_probe_app(
            tmp.path(),
            tag,
            "CrossPresenterProbe",
            &["NAVIGATION", "ALERTS", "DIALOG_COMMANDS"],
            &[
                &anim_path,
                &depart_path,
                &nav_file,
                &modal_file,
                &dialogs_file,
                &content_path,
                &cross_harness_path,
            ],
        )
    };

    // W1 seed 1: bypassing isBeingPresented deferral + dropped-dismissal retry in ModalPresent.swift
    // MUST fail rapid present-then-dismiss.
    let modal_present_race_s1 = modal_src.replacen(
        "if presenter.isBeingPresented || chain.contains(where: \\.isBeingPresented) {",
        "if false, presenter.isBeingPresented || chain.contains(where: \\.isBeingPresented) {",
        1,
    );
    assert_ne!(
        modal_present_race_s1, modal_src,
        "W1 seed 1 isBeingPresented anchor missed"
    );
    let modal_present_race_seed_src = modal_present_race_s1.replacen(
        "if nav.presentingViewController != nil && !nav.isBeingDismissed {",
        "if false, nav.presentingViewController != nil && !nav.isBeingDismissed {",
        1,
    );
    assert_ne!(
        modal_present_race_seed_src, modal_present_race_s1,
        "W1 seed 1 dropped-dismissal retry anchor missed"
    );
    let modal_present_race_seed = build_modal_seed(
        "modal-present-race-seed",
        None,
        Some(&modal_present_race_seed_src),
    )?;

    // W1 seed 2: skipping cancelled-swipe recovery in ModalPresent.swift MUST fail cancelled_swipe.
    let modal_cancel_seed_src = modal_src.replacen(
        "if !checkCancel || cancelled || nav.presentingViewController != nil {",
        "if !checkCancel {",
        1,
    );
    assert_ne!(modal_cancel_seed_src, modal_src);
    let modal_cancel_seed =
        build_modal_seed("modal-cancel-seed", None, Some(&modal_cancel_seed_src))?;

    // W1 seed 3: dropping applyModalBackGuardsHook in presentWaitingModals MUST fail retry_back_guards.
    let modal_guard_seed_src =
        nav_src.replacen("    applyModalBackGuardsHook(self, desired)\n", "", 1);
    assert_ne!(modal_guard_seed_src, nav_src);
    let modal_guard_seed = build_modal_seed("modal-guard-seed", Some(&modal_guard_seed_src), None)?;

    // W1 seed 3b: reverting ModalChain.present stall handling to drop tracking and strip
    // viewControllers on a still-presented controller MUST fail reorder_revert_race.
    let modal_reorder_seed_src = modal_src.replacen(
        "          if nav.presentingViewController == nil {\n            if registered != nil {\n              navigation.removeValue(forKey: item.group)\n              outlets.removeValue(forKey: item.group)\n              reportedBounds.removeValue(forKey: item.group)\n              onDisplaced?(item.group, nav)\n            }\n            nav.setViewControllers([], animated: false)\n          }\n          for group in shown[kept...] where !next.contains(group) && navigation[group] != nil {\n            next.append(group)\n          }",
        "          if registered != nil {\n            navigation.removeValue(forKey: item.group)\n            outlets.removeValue(forKey: item.group)\n            reportedBounds.removeValue(forKey: item.group)\n          }\n          nav.setViewControllers([], animated: false)",
        1,
    );
    assert_ne!(modal_reorder_seed_src, modal_src);
    let modal_reorder_seed =
        build_modal_seed("modal-reorder-seed", None, Some(&modal_reorder_seed_src))?;

    // W1 seed 3c: bypassing retiring-modal controller deferral MUST fail compact_to_regular_resize
    // with empty presenting sheet / premature rip.
    let modal_resize_seed_src = modal_src.replacen(
        "  func holdsRetiringController(_ controller: UIViewController) -> Bool {\n    retiring.contains { nav in\n      nav.presentingViewController != nil && nav.viewControllers.contains { $0 === controller }\n    }\n  }",
        "  func holdsRetiringController(_ controller: UIViewController) -> Bool { false }",
        1,
    );
    assert_ne!(modal_resize_seed_src, modal_src);
    let modal_resize_seed =
        build_modal_seed("modal-resize-seed", None, Some(&modal_resize_seed_src))?;

    // W1 seed 3d: dropping `!modals.isRetiring(next)` in Navigation.swift modalPresenter() MUST
    // fail retiring_modal_presenter by walking onto retiring navA and presenting modal B on top.
    let modal_retiring_presenter_seed_src = nav_src.replacen(
        "modals.group(of: next) == nil, !modals.isRetiring(next)",
        "modals.group(of: next) == nil",
        1,
    );
    assert_ne!(modal_retiring_presenter_seed_src, nav_src);
    let modal_retiring_presenter_seed = build_modal_seed(
        "modal-retiring-presenter-seed",
        Some(&modal_retiring_presenter_seed_src),
        None,
    )?;

    // W1 seed 3e: reverting ModalChain.dispose() to retire(keeping: []) MUST fail
    // dispose_modal_chain by leaving zombie modals after ModalChain deallocates.
    let modal_dispose_seed_src = modal_src.replacen(
        "  func dispose() {\n    dismissEpoch &+= 1\n    dismissalOwners.removeAll()\n    let active = Array(navigation.values) + retiring + displaced.map(\\.nav)\n    (navigation, outlets, order, reportedBounds) = ([:], [:], [], [:])\n    (retiring, displaced) = ([], [])\n    (boundsUpdatePending, pendingAnimated, needsEntryReconcile) = (false, false, false)\n    let depth: (UIViewController) -> Int = {\n      sequence(first: $0, next: \\.presentingViewController).reduce(0) { n, _ in n + 1 }\n    }\n    var seen = Set<ObjectIdentifier>()\n    for nav in active.sorted(by: { depth($0) > depth($1) })\n    where seen.insert(ObjectIdentifier(nav)).inserted {\n      Self.dismissDetached(nav)\n    }\n  }",
        "  func dispose() { retire(keeping: []) }",
        1,
    );
    assert_ne!(
        modal_dispose_seed_src, modal_src,
        "W1 seed 3e modal dispose anchor missed"
    );
    let modal_dispose_seed =
        build_modal_seed("modal-dispose-seed", None, Some(&modal_dispose_seed_src))?;

    // W1 seed 3e2: sheet-first dispose() + bypassing dismissDetached .fullScreen child teardown
    // MUST reproduce UIKit unbalanced appearance transitions on stderr.
    let modal_dispose_order_s1 = modal_src.replacen(
        "active.sorted(by: { depth($0) > depth($1) })",
        "active.sorted(by: { depth($0) < depth($1) })",
        1,
    );
    assert_ne!(
        modal_dispose_order_s1, modal_src,
        "W1 seed 3e2 sort anchor missed"
    );
    let modal_dispose_order_seed_src = modal_dispose_order_s1.replacen(
        "      let fs = chain.dropFirst().reversed().filter { $0.modalPresentationStyle == .fullScreen }\n",
        "      let fs: [UIViewController] = []\n",
        1,
    );
    assert_ne!(
        modal_dispose_order_seed_src, modal_dispose_order_s1,
        "W1 seed 3e2 fs anchor missed"
    );
    let modal_dispose_order_seed = build_modal_seed(
        "modal-dispose-order-seed",
        None,
        Some(&modal_dispose_order_seed_src),
    )?;

    // W1 seed 3f: reverting non-contiguous retire ancestor walk + retiring eviction MUST fail
    // non_contiguous_retire.
    let modal_non_contig_s1 = modal_src.replacen(
        "      if nav.modalPresentationStyle != .fullScreen,\n        sequence(first: presenter, next: \\.presentingViewController).contains(where: {\n          retiringSet.contains(ObjectIdentifier($0))\n        })\n      {\n        continue\n      }",
        "      if nav.modalPresentationStyle != .fullScreen, retiringSet.contains(ObjectIdentifier(presenter)) {\n        continue\n      }",
        1,
    );
    assert_ne!(
        modal_non_contig_s1, modal_src,
        "W1 seed 3f ancestor check anchor missed"
    );
    let modal_non_contig_seed_src = modal_non_contig_s1.replacen(
        "      self.retiring.removeAll { nav in\n        nav.presentingViewController == nil || settled.contains(ObjectIdentifier(nav))\n      }",
        "      self.retiring.removeAll { nav in\n        nav.presentingViewController == nil || retiringSet.contains(ObjectIdentifier(nav))\n      }",
        1,
    );
    assert_ne!(
        modal_non_contig_seed_src, modal_non_contig_s1,
        "W1 seed 3f clearRetired anchor missed"
    );
    let modal_non_contig_seed = build_modal_seed(
        "modal-non-contig-seed",
        None,
        Some(&modal_non_contig_seed_src),
    )?;

    // W1 seed 3g: collapsing a retiring .fullScreen child into a lower retiring .pageSheet
    // dismissal MUST reproduce UIKit unbalanced appearance transitions on stderr and fail
    // stacked_fullscreen_retire.
    let modal_fs_s1 = modal_src.replacen(
        "      if nav.modalPresentationStyle != .fullScreen,\n        sequence(first: presenter, next: \\.presentingViewController).contains(where: {\n          retiringSet.contains(ObjectIdentifier($0))\n        })\n      {",
        "      if sequence(first: presenter, next: \\.presentingViewController).contains(where: {\n          retiringSet.contains(ObjectIdentifier($0))\n        })\n      {",
        1,
    );
    assert_ne!(
        modal_fs_s1, modal_src,
        "W1 seed 3g fullscreen retire skip anchor missed"
    );
    let modal_fs_s2 = modal_fs_s1.replacen(
        "        || (child.modalPresentationStyle == .fullScreen && retiring.contains { $0 === child })",
        "",
        1,
    );
    assert_ne!(
        modal_fs_s2, modal_fs_s1,
        "W1 seed 3g fullscreen dismissWhenReady guard anchor missed"
    );
    let modal_fs_seed_src = modal_fs_s2.replacen(
        "    if let fullScreen = chain.dropFirst().last(where: { $0.modalPresentationStyle == .fullScreen }),",
        "    if false, let fullScreen = chain.dropFirst().last(where: { $0.modalPresentationStyle == .fullScreen }),",
        1,
    );
    assert_ne!(
        modal_fs_seed_src, modal_fs_s2,
        "W1 seed 3g fullscreen child-first anchor missed"
    );
    let modal_fs_retire_seed =
        build_modal_seed("modal-fs-retire-seed", None, Some(&modal_fs_seed_src))?;

    // W1 seed 3h: passing nil-window nav.viewIfLoaded instead of activeTransitionView fallback in
    // Navigation.swift retainDepartingLayers MUST fail detached lower .pageSheet retention.
    let modal_lower_retain_seed_src = nav_src.replacen(
        "                in: nav.viewIfLoaded?.window != nil ? nav.viewIfLoaded : activeTransitionView",
        "                in: nav.viewIfLoaded",
        1,
    );
    assert_ne!(
        modal_lower_retain_seed_src, nav_src,
        "W1 seed 3h retain anchor missed"
    );
    let modal_lower_retain_seed = build_modal_seed(
        "modal-lower-retain-seed",
        Some(&modal_lower_retain_seed_src),
        None,
    )?;

    // W1 seed 4: neutering DialogHost.retainDepartingLayers MUST fail retain_content.
    let dialog_retain_seed_src = dialogs_src.replacen(
        "      host.departingLayers.insert(view.layer)\n",
        "      _ = view.layer\n",
        1,
    );
    assert_ne!(dialog_retain_seed_src, dialogs_src);
    let dialog_retain_seed = build_dialog_seed("dialog-retain-seed", &dialog_retain_seed_src)?;

    // W1 seed 5: bypassing isBeingPresented deferral + dropped-dismissal retry in DialogHost.dismiss
    // MUST fail present_dismiss_race.
    let dialog_present_race_s1 = dialogs_src.replacen(
        "    if dismisser.isBeingPresented || chain.contains(where: \\.isBeingPresented)\n      || childDismissing != nil\n    {",
        "    if false, dismisser.isBeingPresented || chain.contains(where: \\.isBeingPresented)\n      || childDismissing != nil\n    {",
        1,
    );
    assert_ne!(
        dialog_present_race_s1, dialogs_src,
        "W1 seed 5 isBeingPresented anchor missed"
    );
    let dialog_present_race_seed_src = dialog_present_race_s1.replacen(
        "    if stillPresented && !controller.isBeingDismissed {",
        "    if false, stillPresented && !controller.isBeingDismissed {",
        1,
    );
    assert_ne!(
        dialog_present_race_seed_src, dialog_present_race_s1,
        "W1 seed 5 dropped-dismissal retry anchor missed"
    );
    let dialog_present_race_seed =
        build_dialog_seed("dialog-present-race-seed", &dialog_present_race_seed_src)?;

    // W1 seed 6: dropping pendingShows cancellation in close() and acknowledge(Close),
    // repeated toggle cancellation, isRetiring check in toggle, and cascading ShowModal
    // guard MUST fail close_toggle_races.
    let dialog_race_s1 = dialogs_src.replacen(
        "    removePendingShow(id)\n    guard let controller = controllers[id], !hasActiveDismiss(controller) else { return }\n",
        "    guard let controller = controllers[id], !hasActiveDismiss(controller) else { return }\n",
        1,
    );
    assert_ne!(dialog_race_s1, dialogs_src, "W1 seed 6 close anchor missed");
    let dialog_race_s2 = dialog_race_s1.replacen(
        "        if pendingShows[i.target] != nil {\n          removePendingShow(i.target)\n        } else if controllers[i.target]?.presentingViewController == nil\n          || controllers[i.target].map(isRetiring) == true\n          || presented[i.target] == nil\n        {",
        "        if controllers[i.target]?.presentingViewController == nil {",
        1,
    );
    assert_ne!(
        dialog_race_s2, dialog_race_s1,
        "W1 seed 6 toggle anchor missed"
    );
    let dialog_race_seed_src = dialog_race_s2.replacen(
        "          guard presented[node] == nil || controllers[node].map(isRetiring) == true else {\n            continue\n          }\n          show(node)\n        } else {\n          removePendingShow(node)\n          if presented[node] != nil, controllers[node].map(isRetiring) != true {\n            close(node, timing: .afterPostedTurn)\n          }\n        }",
        "          guard presented[node] == nil else { continue }\n          show(node)\n        } else if presented[node] != nil, controllers[node]?.isBeingDismissed != true {\n          close(node, timing: .afterPostedTurn)\n        }",
        1,
    );
    assert_ne!(
        dialog_race_seed_src, dialog_race_s2,
        "W1 seed 6 acknowledge anchor missed"
    );
    let dialog_race_seed = build_dialog_seed("dialog-race-seed", &dialog_race_seed_src)?;

    // W1 seed 6b: gating lowestDismissed on closing[$0] != nil MUST fail
    // close_retire_during_present by leaving a permanent zombie dialog 19.
    let dialog_close_retire_seed_src = dialogs_src.replacen(
        "    let lowestDismissed = cascade.reversed().first { id in\n      retired.contains(id) && controllers[id]?.presentingViewController != nil\n        && controllers[id]?.isBeingDismissed == false\n    }",
        "    let lowestDismissed = cascade.reversed().first { retired.contains($0) && closing[$0] != nil }",
        1,
    );
    assert_ne!(dialog_close_retire_seed_src, dialogs_src);
    let dialog_close_retire_seed =
        build_dialog_seed("dialog-close-retire-seed", &dialog_close_retire_seed_src)?;

    // W1 seed 6c: dropping the in-flight dismissal skip for non-retired children in
    // DialogHost.refresh() MUST fail retire_during_inflight_close by dropping .close and reportStack().
    let dialog_inflight_close_seed_src = dialogs_src.replacen(
        "        if controllers[id].flatMap(inFlightDismissEpoch) != nil {\n          skippedDismissingChild = true\n          continue\n        }\n",
        "",
        1,
    );
    assert_ne!(
        dialog_inflight_close_seed_src, dialogs_src,
        "W1 seed 6c in-flight close anchor missed"
    );
    let dialog_inflight_close_seed = build_dialog_seed(
        "dialog-inflight-close-seed",
        &dialog_inflight_close_seed_src,
    )?;

    // W1 seed 6d: reverting dispose() to only dismiss controllers.values synchronously MUST fail
    // dispose_retiring_during_present by leaving a visible zombie dialog 21.
    let dialog_dispose_seed_src = dialogs_src.replacen(
        "    let active = Array(controllers.values) + dismissEpochs.values.compactMap { $0.controller() }\n    (controllers, controllerIDs, dismissEpochs) = ([:], [:], [:])\n    var seen = Set<ObjectIdentifier>()\n    for controller in active where seen.insert(ObjectIdentifier(controller)).inserted {\n      Self.dismissDetached(controller)\n    }",
        "    let active = Array(controllers.values)\n    (controllers, controllerIDs, dismissEpochs) = ([:], [:], [:])\n    for controller in active\n    where controller.presentingViewController != nil && !controller.isBeingDismissed {\n      controller.presentingViewController?.dismiss(animated: false)\n    }",
        1,
    );
    assert_ne!(
        dialog_dispose_seed_src, dialogs_src,
        "W1 seed 6d dispose anchor missed"
    );
    let dialog_dispose_seed = build_dialog_seed("dialog-dispose-seed", &dialog_dispose_seed_src)?;

    // W1 seed 6e: checking only isBeingDismissed (dropping dismissEpochs) in isRetiring() MUST fail
    // deferred cascading close ShowModal / toggle / show() reopen checks.
    let dialog_deferred_reopen_seed_src = dialogs_src.replacen(
        "      $0.isBeingDismissed || dismissEpochs[ObjectIdentifier($0)]?.controller() === $0",
        "      $0.isBeingDismissed",
        1,
    );
    assert_ne!(
        dialog_deferred_reopen_seed_src, dialogs_src,
        "W1 seed 6e isRetiring anchor missed"
    );
    let dialog_deferred_reopen_seed = build_dialog_seed(
        "dialog-deferred-reopen-seed",
        &dialog_deferred_reopen_seed_src,
    )?;

    // W1 seed 6f: reversing FIFO order in retryPendingShows() (simulating unordered Dictionary
    // iteration) MUST fail pending_shows_fifo.
    let dialog_fifo_s1 = dialogs_src.replacen(
        "    while let id = pendingShowOrder.first {\n",
        "    while let id = pendingShowOrder.last {\n",
        1,
    );
    assert_ne!(
        dialog_fifo_s1, dialogs_src,
        "W1 seed 6f pendingShowOrder loop anchor missed"
    );
    let dialog_fifo_seed_src = dialog_fifo_s1.replacen(
        "      if pendingShowOrder.first == id { break }\n",
        "      if pendingShowOrder.last == id { break }\n",
        1,
    );
    assert_ne!(
        dialog_fifo_seed_src, dialog_fifo_s1,
        "W1 seed 6f pendingShowOrder break anchor missed"
    );
    let dialog_fifo_seed = build_dialog_seed("dialog-fifo-seed", &dialog_fifo_seed_src)?;

    // W1 seed 6g: dropping !hasActiveDismiss(controller) in close(_:) and isRetiring guard in
    // activate case 2, 5 MUST fail reentrant_cascading_close.
    let dialog_reentrant_s1 = dialogs_src.replacen(
        "    guard let controller = controllers[id], !hasActiveDismiss(controller) else { return }\n",
        "    guard let controller = controllers[id] else { return }\n",
        1,
    );
    assert_ne!(
        dialog_reentrant_s1, dialogs_src,
        "W1 seed 6g close guard anchor missed"
    );
    let dialog_reentrant_seed_src = dialog_reentrant_s1.replacen(
        "      case 2, 5:\n        removePendingShow(i.target)\n        if controllers[i.target].map(isRetiring) != true { close(i.target) }",
        "      case 2, 5: close(i.target)",
        1,
    );
    assert_ne!(
        dialog_reentrant_seed_src, dialog_reentrant_s1,
        "W1 seed 6g activate case 2,5 anchor missed"
    );
    let dialog_reentrant_seed =
        build_dialog_seed("dialog-reentrant-close-seed", &dialog_reentrant_seed_src)?;

    // W1 seed 6h: bypassing blockedByQueue in DialogHost.show() MUST fail pending_shows_no_queue_jump.
    let dialog_queue_jump_seed_src = dialogs_src.replacen(
        "    let blockedByQueue = !fromQueue && !pendingShowOrder.isEmpty && pendingShowOrder.first != id\n",
        "    let blockedByQueue = false\n",
        1,
    );
    assert_ne!(
        dialog_queue_jump_seed_src, dialogs_src,
        "W1 seed 6h blockedByQueue anchor missed"
    );
    let dialog_queue_jump_seed =
        build_dialog_seed("dialog-queue-jump-seed", &dialog_queue_jump_seed_src)?;

    // W1 seed 6i: clearing active dismissEpochs unconditionally in removeController MUST fail
    // retire_parent_keeps_cascade_guard.
    let dialog_parent_retire_seed_src = dialogs_src.replacen(
        "    if !(old.isBeingDismissed && dismissEpochs[key]?.controller() === old) {\n      clearDismissEpoch(for: key)\n    }",
        "    clearDismissEpoch(for: key)",
        1,
    );
    assert_ne!(
        dialog_parent_retire_seed_src, dialogs_src,
        "W1 seed 6i removeController dismissEpochs guard anchor missed"
    );
    let dialog_parent_retire_seed =
        build_dialog_seed("dialog-parent-retire-seed", &dialog_parent_retire_seed_src)?;

    // W1 seed 6j: dropping flushRetirements(above:) ordering in completeRequest and clearPending
    // MUST fail pending_middle_request_cascade_order.
    let dialog_middle_req_s1 = dialogs_src.replacen(
        "      if pendingSeq > 0 { flushRetirements(above: pendingSeq) }\n",
        "",
        1,
    );
    assert_ne!(
        dialog_middle_req_s1, dialogs_src,
        "W1 seed 6j cascaded flushRetirements anchor missed"
    );
    let dialog_middle_req_seed_src = dialog_middle_req_s1.replacen(
        "      if seq > 0 { self.flushRetirements(above: seq) }\n",
        "      self.flushRetirements()\n",
        1,
    );
    assert_ne!(
        dialog_middle_req_seed_src, dialog_middle_req_s1,
        "W1 seed 6j clearPending flushRetirements anchor missed"
    );
    let dialog_middle_req_seed =
        build_dialog_seed("dialog-middle-req-seed", &dialog_middle_req_seed_src)?;

    // W1 seed 6k: disabling closeBarrierSeq() MUST fail pending_middle_inflight_upper_close
    // in both Scenario A (premature 72 + duplicate empty stack) and Scenario B (out-of-order 71/72).
    let dialog_inflight_barrier_seed_src = dialogs_src.replacen(
        "  private func closeBarrierSeq() -> UInt64 {\n    max(dismissBarrierSeq(), pendingPostedCloses.max() ?? 0)\n  }",
        "  private func closeBarrierSeq() -> UInt64 { 0 }",
        1,
    );
    assert_ne!(
        dialog_inflight_barrier_seed_src, dialogs_src,
        "W1 seed 6k closeBarrierSeq anchor missed"
    );
    let dialog_inflight_barrier_seed = build_dialog_seed(
        "dialog-inflight-barrier-seed",
        &dialog_inflight_barrier_seed_src,
    )?;

    // W1 seed 6l: checking pending before inFlightDismissEpoch in Dialogs.swift MUST steal 72
    // from 71's owning cascade and fail Scenario C ([73, 71, 72] instead of [73, 72, 71]).
    let dialog_pending_owner_seed_src = dialogs_src.replacen(
        "        if controllers[id].flatMap(inFlightDismissEpoch) != nil {\n          skippedDismissingChild = true\n          continue\n        }\n        if let pending, pending.1 == id {\n          pendingCascaded = pending.0\n          continue\n        }",
        "        if let pending, pending.1 == id {\n          pendingCascaded = pending.0\n          continue\n        }\n        if controllers[id].flatMap(inFlightDismissEpoch) != nil {\n          skippedDismissingChild = true\n          continue\n        }",
        1,
    );
    assert_ne!(
        dialog_pending_owner_seed_src, dialogs_src,
        "W1 seed 6l ownership anchor missed"
    );
    let dialog_pending_owner_seed =
        build_dialog_seed("dialog-pending-owner-seed", &dialog_pending_owner_seed_src)?;

    // W1 seed 6m: omitting barrierSeq in non-cascading close + immediate deferral in
    // postClosedTargets MUST fail Scenario F ([74, 75] instead of [75, 74]).
    let dialog_posted_s1 = dialogs_src.replacen(
        "      postClosedTargets([(seq, target)], timing: timing, barrierSeq: seq)",
        "      postClosedTargets([(seq, target)], timing: timing)",
        1,
    );
    assert_ne!(
        dialog_posted_s1, dialogs_src,
        "W1 seed 6m non-cascading barrier anchor missed"
    );
    let dialog_posted_seed_src = dialog_posted_s1.replacen(
        "        if barrier > seq {",
        "        if false && barrier > seq {",
        1,
    );
    assert_ne!(
        dialog_posted_seed_src, dialog_posted_s1,
        "W1 seed 6m immediate barrier anchor missed"
    );
    let dialog_posted_barrier_seed =
        build_dialog_seed("dialog-posted-barrier-seed", &dialog_posted_seed_src)?;

    // W1 seed 7a: dropping `if retiringDialog(next) { break }` in Navigation.swift
    // modalPresenter() MUST fail modal_skips_retiring_dialog.
    let cross_nav_seed_src = nav_src.replacen("      if retiringDialog(next) { break }\n", "", 1);
    assert_ne!(
        cross_nav_seed_src, nav_src,
        "W1 seed 7a modalPresenter dialog check anchor missed"
    );
    let cross_nav_seed = build_cross_seed("cross-nav-seed", Some(&cross_nav_seed_src), None, None)?;

    // W1 seed 7b: dropping `if host?.modals.isRetiring(next) == true { break }` in Dialogs.swift
    // owner() MUST fail dialog_skips_retiring_modal.
    let cross_dialog_seed_src = dialogs_src.replacen(
        "        if host?.modals.isRetiring(next) == true { break }\n",
        "",
        1,
    );
    assert_ne!(
        cross_dialog_seed_src, dialogs_src,
        "W1 seed 7b DialogHost.owner modal check anchor missed"
    );
    let cross_dialog_seed = build_cross_seed(
        "cross-dialog-seed",
        None,
        None,
        Some(&cross_dialog_seed_src),
    )?;

    // W1 seed 7c: dropping displaced tracking from ModalChain.isRetiring MUST fail
    // dialog_skips_displaced_modal by letting DialogHost mount on doomed displaced navA.
    let cross_displaced_seed_src = modal_src.replacen(
        "      retiring.contains { $0 === vc }\n        || displaced.contains {\n          ($0.epoch == dismissEpoch || $0.nav.isBeingDismissed) && $0.nav === vc\n        }",
        "      retiring.contains { $0 === vc }",
        1,
    );
    assert_ne!(
        cross_displaced_seed_src, modal_src,
        "W1 seed 7c displaced isRetiring anchor missed"
    );
    let cross_displaced_seed = build_cross_seed(
        "cross-displaced-seed",
        None,
        Some(&cross_displaced_seed_src),
        None,
    )?;

    // W1 seed 7d: reverting inFlightDismissEpoch to check controllerIDs instead of DialogHost
    // dismissEpochs ownership MUST fail modal_retire_with_child_dialog_retire.
    let cross_modal_dismiss_seed_src = dialogs_src.replacen(
        "        if let entry = self.dismissEpochs[ObjectIdentifier(ancestor)],\n          entry.ownsCloseTargets, entry.controller() === ancestor\n        {\n          return entry.epoch\n        }",
        "        if self.controllerIDs[ObjectIdentifier(ancestor)] != nil {\n          return 1\n        }",
        1,
    );
    assert_ne!(
        cross_modal_dismiss_seed_src, dialogs_src,
        "W1 seed 7d inFlightDismissEpoch ownership anchor missed"
    );
    let cross_modal_dismiss_seed = build_cross_seed(
        "cross-modal-dismiss-seed",
        None,
        None,
        Some(&cross_modal_dismiss_seed_src),
    )?;

    // W1 seed 7e: reverting activeTransitionView to only check modals.order + dropping nil-view
    // pendingAnimated preservation in presentWaitingModals MUST fail
    // fullscreen_retire_dialog_preserves_pending_animated.
    let cross_fs_s1 = nav_src.replacen(
        "    if let view = modals.windowedView { return view }\n    guard let first = hostViewController()?.presentedViewController else { return nil }\n    return Array(sequence(first: first, next: \\.presentedViewController))\n      .last { $0.viewIfLoaded?.window != nil && $0.viewIfLoaded?.isHidden == false }?\n      .viewIfLoaded",
        "    return modals.order.last { modals.navigation[$0]?.viewIfLoaded?.window != nil }\n      .flatMap { modals.navigation[$0]?.viewIfLoaded }",
        1,
    );
    assert_ne!(
        cross_fs_s1, nav_src,
        "W1 seed 7e activeTransitionView anchor missed"
    );
    let cross_fs_seed_src = cross_fs_s1.replacen(
        "    if transitionView == nil && requested && snapshot?.header.whole == 0\n      && modals.waiting(desired.map(\\.group), above: modalPresenter())\n    {\n      modals.pendingAnimated = true\n    }\n",
        "",
        1,
    );
    assert_ne!(
        cross_fs_seed_src, cross_fs_s1,
        "W1 seed 7e presentWaitingModals pendingAnimated anchor missed"
    );
    let cross_fs_seed = build_cross_seed("cross-fs-seed", Some(&cross_fs_seed_src), None, None)?;

    let mut device = TestSim::acquire(&format!("modal-dialog-anim-{}", std::process::id()))?;
    let outcome = (|| -> exact_apple_tool::Result<()> {
        // Control suites must pass cleanly; verify zero unbalanced appearance transitions
        // warnings on compact-to-regular resize, race suites, and dialog suites.
        for case in [
            "strip_back",
            "gating",
            "reorder_revert_race",
            "present_dismiss_race",
            "cancelled_swipe",
            "retry_back_guards",
            "compact_to_regular_resize",
            "retiring_modal_presenter",
            "dispose_modal_chain",
            "non_contiguous_retire",
            "stacked_fullscreen_retire",
        ] {
            let arg = format!("--only={case}");
            let (case_failures, case_stderr) =
                run_probe(&mut device, &modal_control, "modal-races.json", &[&arg])?;
            assert!(
                case_failures.is_empty(),
                "modal control case {case} failed: {case_failures:?}"
            );
            assert!(
                !case_stderr.contains("Unbalanced calls to begin/end appearance transitions"),
                "modal control case {case} emitted unbalanced appearance transitions warning:\n{case_stderr}"
            );
        }
        for case in [
            "retain_content",
            "present_dismiss_race",
            "close_toggle_races",
            "deferred_cascade_reopen",
            "close_retire_during_present",
            "retire_during_inflight_close",
            "dispose_retiring_during_present",
            "pending_shows_fifo",
            "reentrant_cascading_close",
            "pending_shows_no_queue_jump",
            "retire_parent_keeps_cascade_guard",
            "pending_middle_request_cascade_order",
            "pending_middle_inflight_upper_close",
        ] {
            let arg = format!("--only={case}");
            let (dialog_failures, dialog_stderr) =
                run_probe(&mut device, &dialog_control, "dialog-races.json", &[&arg])?;
            assert!(
                dialog_failures.is_empty(),
                "dialog control case {case} failed: {dialog_failures:?}"
            );
            assert!(
                !dialog_stderr.contains("Unbalanced calls to begin/end appearance transitions"),
                "dialog control case {case} emitted unbalanced appearance transitions warning:\n{dialog_stderr}"
            );
        }
        let (cross_failures, cross_stderr) =
            run_probe(&mut device, &cross_control, "cross-presenter.json", &[])?;
        assert!(
            cross_failures.is_empty(),
            "cross-subsystem presenter control probe failed: {cross_failures:?}"
        );
        assert!(
            !cross_stderr.contains("Unbalanced calls to begin/end appearance transitions"),
            "cross-subsystem presenter control probe emitted unbalanced appearance transitions warning:\n{cross_stderr}"
        );

        // Paired W1 negative seeds MUST fail their targeted assertions.
        let mut seed_run = |product: &exact_apple_tool::build::Product,
                            record: &str,
                            case: &str|
         -> exact_apple_tool::Result<(Vec<String>, String)> {
            let arg = format!("--only={case}");
            run_probe(&mut device, product, record, &[&arg])
        };
        let (f1, _) = seed_run(
            &modal_present_race_seed,
            "modal-races.json",
            "present_dismiss_race",
        )?;
        let (f2, _) = seed_run(&modal_cancel_seed, "modal-races.json", "cancelled_swipe")?;
        let (f3, _) = seed_run(&modal_guard_seed, "modal-races.json", "retry_back_guards")?;
        let (f3b, _) = seed_run(
            &modal_reorder_seed,
            "modal-races.json",
            "reorder_revert_race",
        )?;
        let (f3c, _) = seed_run(
            &modal_resize_seed,
            "modal-races.json",
            "compact_to_regular_resize",
        )?;
        let (f3d, _) = seed_run(
            &modal_retiring_presenter_seed,
            "modal-races.json",
            "retiring_modal_presenter",
        )?;
        let (f3e, _) = seed_run(
            &modal_dispose_seed,
            "modal-races.json",
            "dispose_modal_chain",
        )?;
        let (_, f3e2_stderr) = seed_run(
            &modal_dispose_order_seed,
            "modal-races.json",
            "dispose_modal_chain",
        )?;
        let (f3f, _) = seed_run(
            &modal_non_contig_seed,
            "modal-races.json",
            "non_contiguous_retire",
        )?;
        let (f3g, f3g_stderr) = seed_run(
            &modal_fs_retire_seed,
            "modal-races.json",
            "stacked_fullscreen_retire",
        )?;
        let (f3h, _) = seed_run(
            &modal_lower_retain_seed,
            "modal-races.json",
            "stacked_fullscreen_retire",
        )?;
        let (f4, _) = seed_run(&dialog_retain_seed, "dialog-races.json", "retain_content")?;
        let (f5, _) = seed_run(
            &dialog_present_race_seed,
            "dialog-races.json",
            "present_dismiss_race",
        )?;
        let (f6, _) = seed_run(&dialog_race_seed, "dialog-races.json", "close_toggle_races")?;
        let (f6b, _) = seed_run(
            &dialog_close_retire_seed,
            "dialog-races.json",
            "close_retire_during_present",
        )?;
        let (f6c, _) = seed_run(
            &dialog_inflight_close_seed,
            "dialog-races.json",
            "retire_during_inflight_close",
        )?;
        let (f6d, _) = seed_run(
            &dialog_dispose_seed,
            "dialog-races.json",
            "dispose_retiring_during_present",
        )?;
        let (f6e, _) = seed_run(
            &dialog_deferred_reopen_seed,
            "dialog-races.json",
            "deferred_cascade_reopen",
        )?;
        let (f6f, _) = seed_run(&dialog_fifo_seed, "dialog-races.json", "pending_shows_fifo")?;
        let (f6g, _) = seed_run(
            &dialog_reentrant_seed,
            "dialog-races.json",
            "reentrant_cascading_close",
        )?;
        let (f6h, _) = seed_run(
            &dialog_queue_jump_seed,
            "dialog-races.json",
            "pending_shows_no_queue_jump",
        )?;
        let (f6i, _) = seed_run(
            &dialog_parent_retire_seed,
            "dialog-races.json",
            "retire_parent_keeps_cascade_guard",
        )?;
        let (f6j, _) = seed_run(
            &dialog_middle_req_seed,
            "dialog-races.json",
            "pending_middle_request_cascade_order",
        )?;
        let (f6k, _) = seed_run(
            &dialog_inflight_barrier_seed,
            "dialog-races.json",
            "pending_middle_inflight_upper_close",
        )?;
        let (f6l, _) = seed_run(
            &dialog_pending_owner_seed,
            "dialog-races.json",
            "pending_middle_inflight_upper_close",
        )?;
        let (f6m, _) = seed_run(
            &dialog_posted_barrier_seed,
            "dialog-races.json",
            "pending_middle_inflight_upper_close",
        )?;
        let (f7a, _) = seed_run(
            &cross_nav_seed,
            "cross-presenter.json",
            "modal_skips_retiring_dialog",
        )?;
        let (f7b, _) = seed_run(
            &cross_dialog_seed,
            "cross-presenter.json",
            "dialog_skips_retiring_modal",
        )?;
        let (f7c, _) = seed_run(
            &cross_displaced_seed,
            "cross-presenter.json",
            "dialog_skips_displaced_modal",
        )?;
        let (f7d, _) = seed_run(
            &cross_modal_dismiss_seed,
            "cross-presenter.json",
            "modal_retire_with_child_dialog_retire",
        )?;
        let (f7e, _) = seed_run(
            &cross_fs_seed,
            "cross-presenter.json",
            "fullscreen_retire_dialog_preserves_pending_animated",
        )?;
        assert!(
            f1.iter().any(|f| f.contains("left zombie modal")),
            "W1 modal present-dismiss race seed must fail, got: {f1:?}"
        );
        assert!(
            f2.iter()
                .any(|f| f.contains("cancelled interactive modal dismissal left zombie")),
            "W1 modal cancel-swipe seed must fail, got: {f2:?}"
        );
        assert!(
            f3.iter()
                .any(|f| f.contains("retried modal presentation lost Back guard backAction")),
            "W1 modal retry Back guard seed must fail, got: {f3:?}"
        );
        assert!(
            f3b.iter()
                .any(|f| f.contains("reorder mid-present blanked still-presented navB"))
                && f3b.iter().any(|f| f.contains("orphaned navB above navA")),
            "W1 modal reorder-revert race seed must fail blanking & orphan checks, got: {f3b:?}"
        );
        assert!(
            f3c.iter()
                .any(|f| f.contains("left empty presenting sheet")),
            "W1 compact-to-regular resize seed must fail empty presenting sheet check, got: {f3c:?}"
        );
        assert!(
            f3d.iter()
                .any(|f| f.contains("presented modal B on top of navA")),
            "W1 retiring modal presenter seed must fail modal B on top of navA check, got: {f3d:?}"
        );
        assert!(
            f3e.iter()
                .any(|f| f.contains("active modal mid-present left zombie"))
                && f3e
                    .iter()
                    .any(|f| f.contains("retiring modal mid-present left zombie")),
            "W1 modal dispose seed must fail both active and retiring zombie checks, got: {f3e:?}"
        );
        assert!(
            f3e2_stderr.contains("Unbalanced calls to begin/end appearance transitions"),
            "W1 sheet-first modal dispose seed must reproduce UIKit unbalanced appearance transitions warning, got stderr={f3e2_stderr}"
        );
        assert!(
            f3f.iter().any(|f| f.contains("forced to defer behind nav3"))
                && f3f
                    .iter()
                    .any(|f| f.contains("mounted m4 on doomed nav2 while nav1 was still presented")),
            "W1 non-contiguous retire seed must fail ancestor skip & doomed-nav2 mount checks, got: {f3f:?}"
        );
        assert!(
            f3g_stderr.contains("Unbalanced calls to begin/end appearance transitions")
                && f3g
                    .iter()
                    .any(|f| f.contains("expected .fullScreen child to dismiss first")),
            "W1 stacked .fullScreen retire seed must reproduce UIKit unbalanced appearance transitions warning and dismiss-order failure, got failures={f3g:?}, stderr={f3g_stderr}"
        );
        assert!(
            f3h.iter()
                .any(|f| f.contains("detached lower .pageSheet layer was not retained"))
                && f3h
                    .iter()
                    .any(|f| f.contains("lower .pageSheet lost its content label")),
            "W1 lower .pageSheet retention seed must fail detached layer & content checks, got: {f3h:?}"
        );
        assert!(
            f4.iter()
                .any(|f| f.contains("departing DialogHost sheet root layer not collected")),
            "W1 dialog retain seed must fail, got: {f4:?}"
        );
        assert!(
            f5.iter()
                .any(|f| f.contains("DialogHost rapid present-then-dismiss")),
            "W1 dialog present-dismiss race seed must fail, got: {f5:?}"
        );
        assert!(
            f6.iter().any(|f| f.contains("stale pendingShows"))
                && f6
                    .iter()
                    .any(|f| f.contains("toggle (command 6) during isBeingDismissed"))
                && f6
                    .iter()
                    .any(|f| f.contains("ShowModal during cascading dismissal"))
                && f6
                    .iter()
                    .any(|f| f.contains("acknowledge Close(14) failed to cancel")),
            "W1 dialog close/toggle race seed must fail close, toggle, cascading ShowModal, and acknowledge Close checks, got: {f6:?}"
        );
        assert!(
            f6b.iter().any(|f| f.contains("left zombie dialog 19"))
                && f6b
                    .iter()
                    .any(|f| f.contains("closing dialog 20 exposed zombie dialog 19")),
            "W1 dialog close+retire during present seed must fail zombie & exposed checks, got: {f6b:?}"
        );
        assert!(
            f6c.iter()
                .any(|f| f.contains("close(17) + retire(16) lost reportStack() publication"))
                && f6c
                    .iter()
                    .any(|f| f.contains("close(26) + retire(26) lost reportStack() publication")),
            "W1 dialog retire-during-inflight-close seed must fail both child 17 and child 27 reportStack checks, got: {f6c:?}"
        );
        assert!(
            f6d.iter().any(|f| f.contains("left zombie dialog 21")),
            "W1 dialog dispose-retiring-during-present seed must fail zombie check, got: {f6d:?}"
        );
        assert!(
            f6e.iter()
                .any(|f| f.contains("deferred cascading close dropped ack_show"))
                && f6e
                    .iter()
                    .any(|f| f.contains("deferred cascading close dropped toggle"))
                && f6e
                    .iter()
                    .any(|f| f.contains("deferred cascading close dropped direct_show")),
            "W1 dialog deferred cascading reopen seed must fail ack_show, toggle, and direct_show checks, got: {f6e:?}"
        );
        assert!(
            f6f.iter()
                .any(|f| f.contains("sync queued shows lost FIFO order"))
                && f6f
                    .iter()
                    .any(|f| f.contains("animated queued shows lost FIFO order")),
            "W1 dialog FIFO seed must fail both sync and animated FIFO checks, got: {f6f:?}"
        );
        assert!(
            f6g.iter()
                .any(|f| f.contains("corrupted Close order") || f.contains("duplicated reportStack()")),
            "W1 dialog re-entrant cascading close seed must fail Close order / reportStack check, got: {f6g:?}"
        );
        assert!(
            f6h.iter()
                .any(|f| f.contains("pending_shows_no_queue_jump(false): fresh show(57) jumped FIFO queue"))
                && f6h
                    .iter()
                    .any(|f| f.contains("pending_shows_no_queue_jump(true): fresh show(57) jumped FIFO queue")),
            "W1 dialog queue-jump seed must fail both sync and animated FIFO queue-jump checks, got: {f6h:?}"
        );
        assert!(
            f6i.iter().any(|f| f.contains("after parent retirement corrupted Close order")
                || f.contains("after parent retirement duplicated reportStack()"))
                && f6i.iter().any(|f| {
                    f.contains("sequential retire(61)+retire(62) prematurely fired Close")
                        || f.contains("sequential retire(61)+retire(62) corrupted Close/stacks")
                }),
            "W1 dialog parent-retirement cascade guard seed must fail both close(62) and sequential retire checks, got: {f6i:?}"
        );
        assert!(
            f6j.iter()
                .any(|f| f.contains("pending middle request reversed cascading Close order"))
                && f6j
                    .iter()
                    .any(|f| f.contains("retiring pending middle dialog reversed Close order")),
            "W1 dialog pending middle request seed must fail both completeRequest and clearPending Close order checks, got: {f6j:?}"
        );
        assert!(
            f6k.iter().any(|f| f.contains("Scenario A Close order broken"))
                && f6k
                    .iter()
                    .any(|f| f.contains("Scenario A expected single empty stack publication"))
                && f6k.iter().any(|f| f.contains("Scenario B Close order broken")),
            "W1 dialog in-flight close barrier seed must fail Scenario A (order + duplicate stack) and Scenario B, got: {f6k:?}"
        );
        assert!(
            f6l.iter()
                .any(|f| f.contains("Scenario C Close order broken")),
            "W1 dialog pending-vs-ownership seed must fail Scenario C Close order, got: {f6l:?}"
        );
        assert!(
            f6m.iter()
                .any(|f| f.contains("Scenario F non-cascading posted close overtaken")),
            "W1 dialog non-cascading posted barrier seed must fail Scenario F Close order, got: {f6m:?}"
        );
        assert!(
            f7a.iter()
                .any(|f| f.contains("modalPresenter() walked onto retiring dialog vc30")),
            "W1 cross-subsystem modalPresenter seed must fail retiring dialog check, got: {f7a:?}"
        );
        assert!(
            f7b.iter()
                .any(|f| f.contains("DialogHost.owner() walked onto retiring modal navA")),
            "W1 cross-subsystem DialogHost.owner seed must fail retiring modal check, got: {f7b:?}"
        );
        assert!(
            f7c.iter()
                .any(|f| f.contains("displaced navA was invisible to ModalChain.isRetiring"))
                && f7c
                    .iter()
                    .any(|f| f.contains("mounted dialog 34 on doomed displaced navA")),
            "W1 cross-subsystem displaced modal seed must fail displaced isRetiring & doomed-mount checks, got: {f7c:?}"
        );
        assert!(
            f7d.iter()
                .any(|f| f.contains("ModalChain dismissal misclassified as DialogHost.close")),
            "W1 cross-subsystem ModalChain dismissal ownership seed must fail Close check, got: {f7d:?}"
        );
        assert!(
            f7e.iter()
                .any(|f| f.contains("M2 snapped in without animation after retiring .fullScreen navM1"))
                && f7e.iter().any(|f| {
                    f.contains("downgraded modals.pendingAnimated to false when activeTransitionView == nil")
                }),
            "W1 cross-subsystem fullscreen retiring pendingAnimated seed must fail both M2 animation and nil-view stall checks, got: {f7e:?}"
        );
        Ok(())
    })();
    let deleted = device.delete();
    outcome?;
    deleted
}
