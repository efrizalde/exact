//! Compilation, admission, and P9 isolation verification for app-owned Apple native views
//! (`apple/native-views/NativeViewHost.swift` + app `modules/apple/*.swift`, `LLP 1024`).
use std::fs;
use std::path::Path;
use std::process::Command;

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

#[test]
fn ios_admission_accepts_native_view_with_swift_module_and_refuses_without() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"MapApp","app":{"id":"dev.exact.map","name":"MapApp"},"modules":["map-view"]}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        r#"component App
  state last = ""
  action onMsg(msg: string)
    last = msg
  view
    column
      map-view city="sf" message=onMsg width=200 height=120 testId="map"
      text last testId="last"
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&app.join("app.contract")).unwrap();

    // W1 negative control: missing modules/apple/*.swift must refuse iOS admission.
    let missing = exact_apple_tool::admit_ios_plan(&plan, &app, false);
    assert!(
        missing.is_err(),
        "iOS admission must refuse NativeView without modules/apple/*.swift"
    );
    let err_msgs: Vec<_> = missing
        .unwrap_err()
        .into_iter()
        .map(|r| r.message)
        .collect();
    assert!(
        err_msgs.iter().any(|m| m.contains("modules/apple/*.swift")),
        "unexpected refusal: {err_msgs:?}"
    );

    // Adding a Swift module under modules/apple/ admits the plan.
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(
        app.join("modules/apple/MapModule.swift"),
        r#"import UIKit
final class MapModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    ["map-view": ExactNativeFactory(for: MapModule.self) { _, props, events in MapInstance(props, events) }]
  }
}
let exactModule: ExactModule.Type = MapModule.self
final class MapInstance: ExactNativeInstance {
  private let box = UIView()
  init(_ props: [String: String], _ events: ExactNativeEvents) {
    super.init(events: events)
    try? setProps(props)
  }
  override var view: ExactNativeView { box }
  override func setProps(_ props: [String: String]) throws {}
}
"#,
    )
    .unwrap();
    let admitted = exact_apple_tool::admit_ios_plan(&plan, &app, false);
    assert!(admitted.is_ok(), "expected iOS admission: {admitted:?}");
}

#[cfg(target_os = "macos")]
#[test]
fn native_view_host_and_app_swift_module_typecheck_for_ios_simulator() {
    let temp = tempfile::tempdir().unwrap();
    let scene_h = temp.path().join("Scene.h");
    let bridge_h = temp.path().join("Bridge.h");
    let scene_swift = temp.path().join("Scene.swift");
    let stub = temp.path().join("Stubs.swift");
    let links = temp.path().join("Links.swift");
    let callers = temp.path().join("Callers.swift");
    let app_mod = temp.path().join("AppModule.swift");

    // Real generated scene C header and Swift enums/readers (`exact_scene`).
    fs::write(&scene_h, exact_scene::NATIVE_C_HEADER).unwrap();
    fs::write(
        &bridge_h,
        "#pragma once\n#define NATIVE_HINTS 1\n#include \"Session.h\"\n",
    )
    .unwrap();
    fs::write(&scene_swift, exact_scene::NATIVE_SWIFT).unwrap();

    // Minimal `SessionView` host shell paired with real `Snapshot.swift` and `NativeInput.swift`.
    fs::write(
        &stub,
        r#"import UIKit

final class SessionView: UIView {
  var session: UnsafeMutableRawPointer?
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  func sessionError() -> String { "" }
  func refuse(_ message: String) {}
  func runPosted(activation:Bool = false) {}
  func frameView(_ view: UIView, _ frame: CGRect) { view.frame = frame }
}
"#,
    )
    .unwrap();

    // Real generated Links.swift hooks for `native_views == true`.
    fs::write(
        &links,
        format!(
            "import UIKit\n{}",
            exact_apple_tool::build::native_views::NATIVE_VIEW_HOOKS
        ),
    )
    .unwrap();

    // Unqualified `extension SessionView` call sites matching Applier.swift, ApplierApply.swift,
    // RowRecycle.swift, and Style.swift alongside their private generic fallbacks.
    fs::write(
        &callers,
        r#"import UIKit

extension SessionView {
  func verifyNativeViewHooks(_ id: UInt32, _ view: UIView, _ layer: CALayer?) -> Bool {
    _ = nativeViewType(self)
    nativeViewFace(self, id)
    _ = frameNewNativeView(self, view, .zero)
    clipNativeViewCornersHook(self, id, layer)
    let isNative = isNativeViewHook(self, view)
    retireNativeView(self, view)
    resetRecycledNativeView(self, view)
    disposeNativeViews(self)
    return isNative
  }
}

@inline(__always) private func nativeViewType<T: UIView>(_: T) -> UIView.Type? { nil }
@inline(__always) private func nativeViewFace<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func frameNewNativeView<T: UIView>(_: T, _: UIView, _: CGRect) -> Bool { false }
@inline(__always) private func clipNativeViewCornersHook<T: UIView>(_: T, _: UInt32, _: CALayer?) {}
@inline(__always) private func isNativeViewHook<T: UIView>(_: T, _: UIView) -> Bool { false }
@inline(__always) private func retireNativeView<T: UIView>(_: T, _: UIView) {}
@inline(__always) private func resetRecycledNativeView<T: UIView>(_: T, _: UIView) {}
@inline(__always) private func disposeNativeViews<T: UIView>(_: T) {}
"#,
    )
    .unwrap();

    // App-owned Swift module matching `contract/reference/docs/recipes/native-views.md` verbatim style.
    fs::write(
        &app_mod,
        r#"import UIKit

final class DemoMapModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    [
      "map-view": ExactNativeFactory(for: DemoMapModule.self) { mod, props, events in
        DemoMapInstance(mod, props, events)
      }
    ]
  }
  override func call(_ request: [String: Any]) throws -> [String: Any] {
    ["ok": true]
  }
}
let exactModule: ExactModule.Type = DemoMapModule.self
@MainActor func exactAppModule(_ tag: String) -> (ExactModule.Type, String)? { (exactModule, tag) }

final class DemoMapInstance: ExactNativeInstance {
  private let surface = UIView()
  private let owner: DemoMapModule
  private var ticket: ExactTicket?
  init(_ owner: DemoMapModule, _ props: [String: String], _ events: ExactNativeEvents) {
    self.owner = owner
    super.init(events: events)
    try? setProps(props)
    events.intrinsicSize(CGSize(width: 320, height: 180))
    events.load()
    ticket = owner.context.frames { _ in }
  }
  override var view: ExactNativeView { surface }
  override var containerAutoresizingMask: UIView.AutoresizingMask { .flexibleHeight }
  override func setProps(_ props: [String: String]) throws {
    surface.accessibilityValue = props["city"]
  }
  override func destroy() {
    ticket?.stop()
    ticket = nil
  }
}
"#,
    )
    .unwrap();

    let sdk = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("xcrun iphonesimulator sdk path");
    assert!(sdk.status.success(), "missing iphonesimulator SDK");
    let sdk_path = String::from_utf8_lossy(&sdk.stdout).trim().to_owned();

    let include_dir = repo_root().join("apple/include");
    let snapshot_swift = repo_root().join("apple/swift/Snapshot.swift");
    let native_input_swift = repo_root().join("apple/swift/NativeInput.swift");
    let host_swift = repo_root().join("apple/native-views/NativeViewHost.swift");
    let out = Command::new("xcrun")
        .args([
            "--sdk",
            "iphonesimulator",
            "swiftc",
            "-typecheck",
            "-parse-as-library",
            "-swift-version",
            "5",
            "-sdk",
            &sdk_path,
            "-target",
            "arm64-apple-ios16.0-simulator",
            "-I",
        ])
        .arg(&include_dir)
        .arg("-I")
        .arg(temp.path())
        .arg("-import-objc-header")
        .arg(&bridge_h)
        .arg(&scene_swift)
        .arg(&snapshot_swift)
        .arg(repo_root().join("apple/scene/SceneReads.swift"))
        .arg(&native_input_swift)
        .arg(&stub)
        .arg(&links)
        .arg(&callers)
        .arg(repo_root().join("modules/apple-runtime/ExactAppModules.swift"))
        .arg(repo_root().join("apple/native-views/NativeProviders.swift"))
        .arg(repo_root().join("apple/native-views/NativeMount.swift"))
        .arg(&host_swift)
        .arg(&app_mod)
        .output()
        .expect("run swiftc typecheck");
    assert!(
        out.status.success(),
        "NativeViewHost.swift + Links.swift + app module failed to typecheck:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires macOS Xcode + iOS Simulator runtime"]
fn container_autoresizing_mask_follows_mount_update_rollback_and_teardown(
) -> exact_apple_tool::Result<()> {
    let sdk_out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("xcrun iphonesimulator sdk path");
    assert!(sdk_out.status.success(), "missing iphonesimulator SDK");
    let sdk = String::from_utf8_lossy(&sdk_out.stdout).trim().to_owned();
    let target = if cfg!(target_arch = "aarch64") {
        "arm64-apple-ios17.0-simulator"
    } else {
        "x86_64-apple-ios17.0-simulator"
    };

    let temp = tempfile::tempdir().unwrap();
    let harness = temp.path().join("ContainerMaskHarness.swift");
    fs::write(
        &harness,
        r#"
import Foundation
import UIKit

enum SceneNativeEvent: UInt32 {
  case activate = 1, controlchange, hoverenter, hoverleave, focus, blur, key, submit, load, message
}

struct TestError: Error {}

final class MaskModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    [
      "masked": ExactNativeFactory(for: MaskModule.self) { _, props, events in
        if props["fail"] == "1" { throw TestError() }
        return MaskedInstance(props, events)
      },
      "plain": ExactNativeFactory(for: MaskModule.self) { _, _, events in
        PlainInstance(events: events)
      },
    ]
  }
}

final class MaskedInstance: ExactNativeInstance {
  private let surface = UIView()
  private var mask: UIView.AutoresizingMask = .flexibleHeight
  init(_ props: [String: String], _ events: ExactNativeEvents) {
    super.init(events: events)
    try? setProps(props)
  }
  override var view: ExactNativeView { surface }
  override var containerAutoresizingMask: UIView.AutoresizingMask { mask }
  override func setProps(_ props: [String: String]) throws {
    if props["mode"] == "both" {
      mask = [.flexibleWidth, .flexibleHeight]
    } else if props["mode"] == "none" {
      mask = []
    } else {
      mask = .flexibleHeight
    }
  }
}

final class PlainInstance: ExactNativeInstance {
  private let surface = UIView()
  override init(events: ExactNativeEvents) { super.init(events: events) }
  override var view: ExactNativeView { surface }
}

@MainActor func exactAppModule(_ tag: String) -> (ExactModule.Type, String)? {
  tag == "masked" || tag == "plain" ? (MaskModule.self, tag) : nil
}

@main
@MainActor
struct ContainerMaskMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let owner = NSObject()
    let host = AppModuleHost.owned(by: owner)
    let superview = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 100))
    let container = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 100))
    superview.addSubview(container)

    let mount = NativeMount()
    // 1. Mount applies containerAutoresizingMask and resizes container + child with superview.
    try! mount.configure(owner: owner, parent: container, node: 1, generation: 1, payload: "masked\0{}", accepted: true) { _, _ in }
    check(container.autoresizingMask == .flexibleHeight, "mount must apply containerAutoresizingMask")
    superview.bounds = CGRect(x: 0, y: 0, width: 200, height: 180)
    superview.layoutIfNeeded()
    check(abs(container.frame.height - 180) < 0.5, "superview resize must resize container via mask")
    check(abs((mount.instance?.view.frame.height ?? 0) - 180) < 0.5, "child must follow container resize")

    // 2. In-place setProps updates and clears containerAutoresizingMask.
    try! mount.configure(owner: owner, parent: container, node: 1, generation: 1, payload: "masked\0{\"mode\":\"both\"}", accepted: true) { _, _ in }
    check(container.autoresizingMask == [.flexibleWidth, .flexibleHeight], "in-place setProps must update mask")
    try! mount.configure(owner: owner, parent: container, node: 1, generation: 1, payload: "masked\0{\"mode\":\"none\"}", accepted: true) { _, _ in }
    check(container.autoresizingMask == [], "in-place setProps must clear mask when empty")

    // 3. Unacknowledged revision rollback resets containerAutoresizingMask.
    try! mount.configure(owner: owner, parent: container, node: 1, generation: 2, payload: "masked\0{}", accepted: false) { _, _ in }
    check(container.autoresizingMask == .flexibleHeight, "staged mount must apply mask")
    host.applied(false)
    check(container.autoresizingMask == [], "refusal rollback must reset containerAutoresizingMask")

    // 4. Empty tag name resets containerAutoresizingMask.
    try! mount.configure(owner: owner, parent: container, node: 1, generation: 3, payload: "masked\0{}", accepted: true) { _, _ in }
    check(container.autoresizingMask == .flexibleHeight, "remount must apply mask")
    try! mount.configure(owner: owner, parent: container, node: 1, generation: 4, payload: "", accepted: true) { _, _ in }
    check(container.autoresizingMask == [], "empty tag teardown must reset containerAutoresizingMask")

    // 5. Creation failure resets containerAutoresizingMask.
    try! mount.configure(owner: owner, parent: container, node: 1, generation: 5, payload: "masked\0{}", accepted: true) { _, _ in }
    try! mount.configure(owner: owner, parent: container, node: 1, generation: 6, payload: "masked\0{\"fail\":\"1\"}", accepted: true) { _, _ in }
    check(container.autoresizingMask == [], "creation failure must reset containerAutoresizingMask")

    // 6. Unregistered tag error after teardown resets containerAutoresizingMask.
    try! mount.configure(owner: owner, parent: container, node: 1, generation: 7, payload: "masked\0{}", accepted: true) { _, _ in }
    do {
      try mount.configure(owner: owner, parent: container, node: 1, generation: 8, payload: "unknown\0{}", accepted: true) { _, _ in }
      check(false, "unknown tag must throw")
    } catch {}
    check(container.autoresizingMask == [], "reconfigure error must reset containerAutoresizingMask")

    // 7. Explicit teardown resets containerAutoresizingMask.
    try! mount.configure(owner: owner, parent: container, node: 1, generation: 9, payload: "masked\0{}", accepted: true) { _, _ in }
    mount.teardown()
    check(container.autoresizingMask == [], "teardown must reset containerAutoresizingMask")

    // 8. Default empty mask preserves an externally installed autoresizingMask (e.g. tab accessory).
    container.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    try! mount.configure(owner: owner, parent: container, node: 2, generation: 1, payload: "plain\0{}", accepted: true) { _, _ in }
    check(container.autoresizingMask == [.flexibleWidth, .flexibleHeight], "default empty mask must not clobber external mask")
    mount.teardown()
    check(container.autoresizingMask == [.flexibleWidth, .flexibleHeight], "teardown of default mask must preserve external mask")

    // 9. Tab accessory adoption and release compose cleanly with module mask updates (B2).
    container.autoresizingMask = []
    try! mount.configure(owner: owner, parent: container, node: 3, generation: 1, payload: "masked\0{}", accepted: true) { _, _ in }
    check(container.autoresizingMask == .flexibleHeight, "initial module mask must be flexibleHeight")
    mount.setAccessoryAdopted(true, on: container)
    check(container.autoresizingMask == [.flexibleWidth, .flexibleHeight], "accessory adoption must set both flexible dimensions")
    // Empty props update while adopted must NOT clear accessory mask.
    try! mount.configure(owner: owner, parent: container, node: 3, generation: 1, payload: "masked\0{\"mode\":\"none\"}", accepted: true) { _, _ in }
    check(container.autoresizingMask == [.flexibleWidth, .flexibleHeight], "empty props update while adopted must keep accessory mask")
    superview.bounds = CGRect(x: 0, y: 0, width: 260, height: 220)
    superview.layoutIfNeeded()
    check(abs(container.frame.width - 260) < 0.5 && abs(container.frame.height - 220) < 0.5, "adopted container must track wrapper width and height")
    // Request flexibleHeight again while adopted, then release without props change.
    try! mount.configure(owner: owner, parent: container, node: 3, generation: 1, payload: "masked\0{}", accepted: true) { _, _ in }
    mount.setAccessoryAdopted(false, on: container)
    check(container.autoresizingMask == .flexibleHeight, "accessory release must restore active module mask")
    // Identical masks from both owners then release must retain module's both-dimensions mask.
    try! mount.configure(owner: owner, parent: container, node: 3, generation: 1, payload: "masked\0{\"mode\":\"both\"}", accepted: true) { _, _ in }
    mount.setAccessoryAdopted(true, on: container)
    mount.setAccessoryAdopted(false, on: container)
    check(container.autoresizingMask == [.flexibleWidth, .flexibleHeight], "accessory release must preserve identical module mask")
    // Rejected update while adopted must keep accessory mask until release, then restore empty.
    mount.setAccessoryAdopted(true, on: container)
    try! mount.configure(owner: owner, parent: container, node: 3, generation: 2, payload: "masked\0{}", accepted: false) { _, _ in }
    host.applied(false)
    check(container.autoresizingMask == [.flexibleWidth, .flexibleHeight], "rejected update while adopted must keep accessory mask")
    mount.setAccessoryAdopted(false, on: container)
    check(container.autoresizingMask == [], "release after rejected update must restore external empty mask")

    print("NATIVE_CONTAINER_MASK_PASSED")
    exit(0)
  }
}
"#,
    )
    .unwrap();

    let mount_src =
        fs::read_to_string(repo_root().join("apple/native-views/NativeMount.swift")).unwrap();
    let compile = |src: &str, name: &str| -> std::path::PathBuf {
        let mount_path = temp.path().join(format!("{name}-NativeMount.swift"));
        let bin = temp.path().join(name);
        fs::write(&mount_path, src).unwrap();
        let build = Command::new("xcrun")
            .args([
                "--sdk",
                "iphonesimulator",
                "swiftc",
                "-parse-as-library",
                "-swift-version",
                "5",
                "-sdk",
                &sdk,
                "-target",
                target,
            ])
            .arg(repo_root().join("modules/apple-runtime/ExactAppModules.swift"))
            .arg(repo_root().join("apple/native-views/NativeProviders.swift"))
            .arg(&mount_path)
            .arg(&harness)
            .arg("-o")
            .arg(&bin)
            .output()
            .expect("compile container mask probe");
        assert!(
            build.status.success(),
            "swiftc failed for {name}:\n{}",
            String::from_utf8_lossy(&build.stderr)
        );
        bin
    };

    let control_bin = compile(&mount_src, "control");

    // W1 negative control 1: disabling applyEffectiveMask write MUST fail mount check.
    let sync_anchor = "        parent.autoresizingMask = effective\n";
    assert_eq!(mount_src.matches(sync_anchor).count(), 1);
    let seeded_sync = mount_src.replacen(sync_anchor, "", 1);
    let w1_sync_bin = compile(&seeded_sync, "w1-sync-seed");

    // W1 negative control 2: omitting teardown mask reset MUST fail rollback check.
    let teardown_anchor = "      requestedMask = []\n      if let parent = container { applyEffectiveMask(parent) }\n";
    assert_eq!(mount_src.matches(teardown_anchor).count(), 1);
    let seeded_teardown = mount_src.replacen(teardown_anchor, "", 1);
    let w1_teardown_bin = compile(&seeded_teardown, "w1-teardown-seed");

    let mut device = exact_apple_tool::simulator::Simulator::named("native-container-mask")?;
    let outcome = (|| -> exact_apple_tool::Result<()> {
        let run = |bin: &Path| {
            Command::new("xcrun")
                .args(["simctl", "spawn", &device.id, bin.to_str().unwrap()])
                .output()
                .map_err(|e| exact_apple_tool::Failure::from(format!("simctl spawn failed: {e}")))
        };

        let control = run(&control_bin)?;
        assert!(
            control.status.success()
                && String::from_utf8_lossy(&control.stdout)
                    .contains("NATIVE_CONTAINER_MASK_PASSED"),
            "control container mask probe failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&control.stdout),
            String::from_utf8_lossy(&control.stderr)
        );

        let w1_sync = run(&w1_sync_bin)?;
        let w1_sync_err = String::from_utf8_lossy(&w1_sync.stderr);
        assert!(
            !w1_sync.status.success()
                && w1_sync_err.contains("FAIL: mount must apply containerAutoresizingMask"),
            "W1 syncContainerMask seed must fail mount check, stderr:\n{w1_sync_err}"
        );

        let w1_teardown = run(&w1_teardown_bin)?;
        let w1_teardown_err = String::from_utf8_lossy(&w1_teardown.stderr);
        assert!(
            !w1_teardown.status.success()
                && w1_teardown_err
                    .contains("FAIL: refusal rollback must reset containerAutoresizingMask"),
            "W1 teardown seed must fail rollback check, stderr:\n{w1_teardown_err}"
        );
        Ok(())
    })();
    let deleted = device.delete();
    outcome?;
    deleted
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds a Core app and opens it on an owned iOS simulator"]
fn standalone_native_view_reaches_contract_and_preserves_its_accessibility_subtree(
) -> exact_apple_tool::Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Panel","app":{"id":"dev.exact.panel","name":"Panel"},"modules":["city-panel"]}"#,
    ).unwrap();
    // No links, fields, test identifiers or accessibility roles to select extra input paths.
    let source = app.join("app.contract");
    fs::write(
        &source,
        r#"component App:
  state city = "sf"
  action receive(value: string):
    city = value
  view:
    main:
      city-panel city=city message=receive width=200 height=120
"#,
    )
    .unwrap();
    fs::write(app.join("modules/apple/Panel.swift"), r#"import UIKit
let exactModule: ExactModule.Type = PanelModule.self
final class PanelModule: ExactModule {
  var rejected = false
  var destroyed = false
  override class var views: [String: ExactNativeFactory] {
    ["city-panel": ExactNativeFactory(for: PanelModule.self) { module, props, events in
      Panel(module, props["city"]!, events)
    }]
  }
}
final class Panel: ExactNativeInstance {
  let control = UIButton()
  let module: PanelModule
  override var view: UIView { control }
  init(_ module: PanelModule, _ city: String, _ events: ExactNativeEvents) {
    self.module = module
    super.init(events: events)
    if city == "oslo" {
      precondition(module.rejected && module.destroyed)
    }
    DispatchQueue.main.async { [weak self] in self?.events.message(city == "sf" ? "oslo" : "tokyo") }
  }
  override func destroy() { module.destroyed = true }
  override func setProps(_ props: [String: String]) throws {
    if props["city"] == "oslo" {
      module.rejected = true
      throw CocoaError(.userCancelled)
    }
    guard props["city"] == "tokyo" else { return }
    precondition(module.rejected && module.destroyed)
    DispatchQueue.main.async { [weak self] in
      guard let box = self?.control.superview else { return }
      var ancestor = box.superview
      while let parent = ancestor {
        if let session = parent as? SessionView {
          let visible = session.accessibleContent(nil).contains { ($0 as? UIView) === box }
          let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
          let result = visible ? "visible" : "missing"
          try? result.write(to: dir.appendingPathComponent("result"), atomically: true, encoding: .utf8)
          return
        }
        ancestor = parent.superview
      }
    }
  }
}
"#).unwrap();
    run_native_panel(&source, "panel")
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "drives a native surface and a glass button on an owned iOS simulator"]
fn a_labeled_surface_keeps_its_controls_and_the_overlay_keeps_its_symbol(
) -> exact_apple_tool::Result<()> {
    map_overlay(
        "map",
        r#"routes nav:
  map "/"
"#,
        r#"main viewport-fit="cover" interactive-widget="resizes-visual" navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` position="absolute" inset=0 -exact-safe-area-ignore="container":"#,
    )
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "drives a map with only a button-owned conditional on an owned iOS simulator"]
fn a_map_without_navigation_keeps_its_conditional_button_caption() -> exact_apple_tool::Result<()> {
    map_overlay(
        "plain-map",
        "",
        r#"main viewport-fit="cover" interactive-widget="resizes-visual" width="100%" height="100%":
      column width="100%" height="100%":
        column position="absolute" inset=0 -exact-safe-area-ignore="container":"#,
    )
}

#[cfg(target_os = "macos")]
fn map_overlay(fixture: &str, routes: &str, root: &str) -> exact_apple_tool::Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Map","app":{"id":"dev.exact.map","name":"Map"},"modules":["map-surface"]}"#,
    )
    .unwrap();
    let source = app.join("app.contract");
    fs::write(&source, format!(r#"{routes}component App:
  state intro = "   "
  state open = false
  action toggle:
    open = !open
  view:
    {root}
          map-surface aria-label=(open ? "Selected landmarks" : "Every landmark") flex=1 width="100%" -exact-safe-area-ignore="container keyboard"
          column position="absolute" left=32 top=110 gap=12:
            button press=toggle width=62 height=46 aria-label="Plain glyph":
              image (open ? "symbol:close" : "symbol:sf/star.fill") -exact-tint-color="light-dark(#ff0055, #00ff55)"
            button press=toggle buttonStyle="filled" width=152 height=46:
              if !open:
                image "symbol:sf/map.fill" font-size=24 font-weight=700 -exact-tint-color="light-dark(#ff0055, #00ff55)"
              text intro font-size=36 color="red"
              text "  Trail  " font-size=14 font-weight=400 color="light-dark(#0000ff, #00ff00)"
            button press=toggle width=152 height=46:
              image (open ? "symbol:sf/exact.unavailable" : "symbol:sf/map.fill") font-size=24 font-weight=700
              text intro font-size=36 color="red"
              text "  Park  " font-size=14 font-weight=400 color="light-dark(#0000ff, #00ff00)"
          column position="absolute" left=32 top=300 align-items="flex-start":
            button press=toggle buttonStyle="prominent-glass":
              text (open ? "View Directions" : "Learn More")
          column position="absolute" left=32 top=370 align-items="flex-start":
            button press=toggle padding=0:
              text (open ? "Select All" : "Select")
          column position="absolute" left=32 top=430 align-items="flex-start":
            button press=toggle padding-inline=4:
              text "Select"
          column position="absolute" left=32 top=490 align-items="flex-start":
            button press=toggle padding-block=3:
              text "Select"
          column position="absolute" left=32 top=550 align-items="flex-start":
            button press=toggle:
              text "Select"
          column position="absolute" inset=0 pointer-events="none" padding-bottom="var(--exact-safe-area-inset-bottom, 0px)":
            column flex=1 position="relative" pointer-events="none":
              column position="absolute" right=16 bottom=16 width=74 align-items="center" glassGroup=16 pointer-events="auto":
                button press=toggle buttonStyle="glass" width=48 height=46 aria-label=(open ? "Hide badges" : "Show badges"):
                  image (open ? "symbol:close" : "symbol:sf/hexagon.fill") font-size=17 font-weight=500
"#)).unwrap();
    fs::write(app.join("modules/apple/Map.swift"), r#"import UIKit
let exactModule: ExactModule.Type = MapModule.self
final class MapModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    ["map-surface": ExactNativeFactory(for: MapModule.self) { _, _, events in MapSurface(events: events) }]
  }
}
final class MapSurface: ExactNativeInstance {
  private let surface = UIButton()
  private weak var original: UIButton?
  private weak var originalTrail: UIButton?
  private var failures: [String] = []
  override var view: UIView { surface }
  override init(events: ExactNativeEvents) {
    super.init(events: events)
    surface.isAccessibilityElement = true
    surface.accessibilityLabel = "Map controls"
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { [weak self] in self?.check(0) }
  }

  private func check(_ step: Int) {
    guard let window = surface.window, let box = surface.superview else { return }
    window.layoutIfNeeded()
    let open = step == 2
    let dark = window.traitCollection.userInterfaceStyle == .dark
    if step > 0 && window.traitCollection.userInterfaceStyle != window.overrideUserInterfaceStyle {
      failures.append("appearance did not switch")
    }
    let tint = UIColor(red: dark ? 0 : 1, green: dark ? 1 : 0, blue: 1/3, alpha: 1)
    let label = open ? "Selected landmarks" : "Every landmark"
    if box.isAccessibilityElement || box.accessibilityLabel != label
        || !surface.isAccessibilityElement || surface.accessibilityLabel != "Map controls" {
      failures.append("map control hidden or mislabeled")
    }
    if step == 0 {
      if surface.convert(surface.bounds, to: window) != window.bounds
          || surface.safeAreaInsets != window.safeAreaInsets {
        failures.append("native safe area")
      }
      let mid = CGPoint(x: window.bounds.midX, y: window.bounds.midY)
      if window.hitTest(mid, with: nil) !== surface { failures.append("overlay blocked the map") }
    }
    guard let plain = window.hitTest(CGPoint(x: 63, y: 133), with: nil) as? UIButton,
          let trail = window.hitTest(CGPoint(x: 108, y: 191), with: nil) as? UIButton else {
      finish("plain or mixed button hit")
      return
    }
    if !shows(open ? "xmark" : "star.fill", on: plain, tint: tint) { failures.append("plain symbol at step \(step)") }
    if step == 0 { originalTrail = trail }
    if originalTrail !== trail { failures.append("conditional button remounted") }
    if trail.configuration?.title != "Trail"
        || (open ? trail.currentImage != nil : !shows("map.fill", on: trail, tint: tint)) {
      failures.append("title and conditional symbol")
    }
    let glyph = UIImage.SymbolConfiguration(font: .systemFont(ofSize: 24, weight: .bold))
    if !open && trail.configuration?.preferredSymbolConfigurationForImage != glyph {
      failures.append("symbol size or weight")
    }
    if trail.titleLabel?.font != UIFont.systemFont(ofSize: 14, weight: .regular) {
      failures.append("title size or weight")
    }
    guard let park = window.hitTest(CGPoint(x: 108, y: 249), with: nil) as? UIButton else {
      finish("plain caption hit")
      return
    }
    for (name, ink) in [("styled", trail.configuration?.baseForegroundColor), ("plain", park.titleColor(for: .normal))] {
      var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
      if ink?.resolvedColor(with: window.traitCollection).getRed(&red, green: &green, blue: &blue, alpha: &alpha) != true
          || red > 0.01 || abs(green - (dark ? 1 : 0)) > 0.01
          || abs(blue - (dark ? 0 : 1)) > 0.01 || alpha < 0.99 {
        failures.append("\(name) title ink at step \(step)")
      }
    }
    if park.currentTitle != "Park" || park.titleLabel?.font != UIFont.systemFont(ofSize: 14, weight: .regular)
        || (open ? park.currentImage != nil : !shows("map.fill", on: park)) {
      failures.append("unavailable symbol changed the title at step \(step)")
    }
    guard let more = window.hitTest(CGPoint(x: 56, y: 316), with: nil) as? UIButton,
        let title = more.titleLabel, more !== surface else {
      finish("automatic caption hit")
      return
    }
    let expected = open ? "View Directions" : "Learn More"
    let preferred = more.intrinsicContentSize
    let text = title.intrinsicContentSize
    if more.configuration?.title != expected || abs(more.bounds.width - preferred.width) > 1
        || abs(more.bounds.height - preferred.height) > 1
        || title.bounds.width + 1 < text.width || abs(title.bounds.height - text.height) > 1 {
      failures.append("caption \(expected) frame \(more.bounds.size) preferred \(preferred) label \(title.bounds.size) text \(text)")
    }
    if trail.bounds.size != CGSize(width: 152, height: 46) { failures.append("fixed frame") }
    func caption(_ y: CGFloat) -> UIButton? {
      window.hitTest(CGPoint(x: 42, y: y + 10), with: nil) as? UIButton
    }
    guard let bare = caption(370), let inline = caption(430), let block = caption(490),
          let standard = caption(550), let title = bare.titleLabel, let caption = standard.titleLabel else {
      finish("padded button hit")
      return
    }
    let textSize = caption.intrinsicContentSize
    if bare.currentTitle != (open ? "Select All" : "Select")
        || bare.bounds.width < title.intrinsicContentSize.width
        || bare.bounds.width - title.intrinsicContentSize.width > 1
        || title.bounds.height > title.font.lineHeight + 1
        || abs(bare.bounds.height - title.intrinsicContentSize.height) > 1
        || abs(inline.bounds.width - textSize.width - 8) > 1
        || abs(block.bounds.height - textSize.height - 6) > 1
        || inline.bounds.height != standard.bounds.height || block.bounds.width != standard.bounds.width
        || standard.bounds.height <= textSize.height || standard.bounds.width <= textSize.width {
      failures.append("button padding title \(textSize) zero \(bare.bounds.size) inline \(inline.bounds.size) block \(block.bounds.size) default \(standard.bounds.size)")
    }
    let safe = window.safeAreaLayoutGuide.layoutFrame
    let point = CGPoint(x: safe.maxX - 53, y: safe.maxY - 39)
    guard let button = window.hitTest(point, with: nil) as? UIButton, button !== surface else {
      finish("badge hit")
      return
    }
    if step == 0 { original = button }
    if original !== button { failures.append("button remounted") }
    if button.accessibilityLabel != (open ? "Hide badges" : "Show badges")
        || abs(button.convert(button.bounds, to: window).maxY - (safe.maxY - 16)) > 0.5 {
      failures.append("badge placement or state at step \(step)")
    }
    let symbol = open ? "xmark" : "hexagon.fill"
    if !shows(symbol, on: button) {
      failures.append("missing badge symbol at step \(step)")
    }
    if step == 3 { finish(nil); return }
    if step == 0 {
      window.overrideUserInterfaceStyle = dark ? .light : .dark
    } else {
      button.sendActions(for: .touchUpInside)
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [weak self] in self?.check(step + 1) }
  }

  private func shows(_ name: String, on button: UIButton, tint: UIColor? = nil) -> Bool {
    guard let icon = button.configuration?.image ?? button.currentImage, let symbol = UIImage(systemName: name, compatibleWith: button.traitCollection)
    else { return false }
    let expected = tint.map { symbol.withTintColor($0, renderingMode: .alwaysOriginal) } ?? symbol
    guard icon.isEqual(expected),
          let face = button.imageView, face.image != nil,
          !face.isHidden, !face.bounds.isEmpty else { return false }
    return button.bounds.contains(face.convert(face.bounds, to: button))
  }

  private func finish(_ error: String?) {
    if let error { failures.append(error) }
    let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("result")
    let result = failures.isEmpty ? "visible" : failures.joined(separator: ", ")
    try? result.write(to: url, atomically: true, encoding: .utf8)
  }
}
"#).unwrap();
    run_native_panel(&source, fixture)
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "drives native view clipping on an owned iOS simulator"]
fn native_view_clips_follow_the_scene_and_clear_on_reuse() -> exact_apple_tool::Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Clip","app":{"id":"dev.exact.clip","name":"Clip"},"modules":["clip-panel"]}"#,
    )
    .unwrap();
    let source = app.join("app.contract");
    fs::write(
        &source,
        r#"component App:
  view:
    main:
      column:
        clip-panel width=200 height=56
        clip-panel width=200 height=56 border-radius=12
        clip-panel width=200 height=56 overflow="hidden"
        clip-panel width=200 height=56 overflow="hidden" border-radius=15
"#,
    )
    .unwrap();
    fs::write(
        app.join("modules/apple/Clip.swift"),
        include_str!("appearance/NativeViewClip.swift"),
    )
    .unwrap();
    run_native_panel(&source, "clip")
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "drives intrinsic measurements on an owned iOS simulator"]
fn native_view_measures_during_creation_and_after_mount() -> exact_apple_tool::Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(app.join("app.json"), r#"{"name":"Size","app":{"id":"dev.exact.size","name":"Size"},"modules":["measured-panel"]}"#).unwrap();
    let source = app.join("app.contract");
    fs::write(
        &source,
        r#"component App:
  view:
    main:
      column align-items="flex-start":
        measured-panel
"#,
    )
    .unwrap();
    fs::write(
        app.join("modules/apple/Size.swift"),
        include_str!("appearance/NativeViewSize.swift"),
    )
    .unwrap();
    run_native_panel(&source, "size")
}

#[cfg(target_os = "macos")]
fn run_native_panel(source: &Path, fixture: &str) -> exact_apple_tool::Result<()> {
    use exact_apple_tool::{build, simulator::Simulator};
    use std::time::{Duration, Instant};
    let name = format!("native-{fixture}-{}", std::process::id());
    let product = build::build_app_core_from(
        build::Options {
            simulator: true,
            development: false,
            reference: false,
        },
        &name,
        source,
    )?;
    assert_eq!(
        product.bundle.join("ExactModules.json").is_file(),
        matches!(fixture, "local-modules" | "document" | "protocol")
    );
    if fixture == "document" {
        local_fixture::verify_document(&product.bundle);
    }
    let mut device = Simulator::fresh_named(&name)?;
    let result = (|| -> exact_apple_tool::Result<_> {
        device.install(&product)?;
        let report = device.documents(&product)?.join("result");
        let args: &[&str] = if fixture == "protocol" {
            &["--url", "sample://p/abc"]
        } else {
            &[]
        };
        device.start(&product, args)?;
        let deadline = Instant::now() + Duration::from_secs(12);
        while !report.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(fs::read_to_string(report).ok())
    })();
    device.delete()?;
    assert_eq!(result?.as_deref(), Some("visible"));
    Ok(())
}

#[cfg(target_os = "macos")]
#[path = "native_views/fixture.rs"]
mod local_fixture;

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds two providers and opens the app on an owned iOS simulator"]
fn local_packages_deliver_a_typed_event_and_answer_a_call() -> exact_apple_tool::Result<()> {
    let app = tempfile::tempdir().unwrap();
    local_fixture::create(app.path(), "ios");
    use exact_js_ts_build::{build_with_default_tools, compile_to_ibc, BuildMode, BuildRequest};
    let plan = contract::compile_path(&app.path().join("app.contract")).unwrap();
    let built = build_with_default_tools(&BuildRequest {
        app_dir: app.path(),
        entry_file: "app.ts",
        contract_dts: &contract::typescript(&plan).unwrap(),
        expected_sources: &["lookup".into()],
        dep_root: None,
        grants: Default::default(),
        mode: BuildMode::Release,
    })
    .unwrap();
    fs::write(app.path().join("app.ibc"), compile_to_ibc(&built).unwrap()).unwrap();
    run_native_panel(&app.path().join("app.contract"), "local-modules")
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds Shop and opens its search route on an owned iOS simulator"]
fn shop_loads_local_modules_in_the_search_tab() -> exact_apple_tool::Result<()> {
    use exact_apple_tool::{build, simulator::Simulator};
    let name = format!("native-shop-{}", std::process::id());
    let product = build::build_app_core_from(
        build::Options {
            simulator: true,
            development: false,
            reference: false,
        },
        &name,
        &repo_root().join("apps/shop/app.contract"),
    )?;
    let receipt = fs::read_to_string(product.bundle.join("ExactModules.json")).unwrap();
    assert!(receipt.contains("local/item-entry") && receipt.contains("local/item-code"));
    let mut device = Simulator::fresh_named(&name)?;
    let result = (|| -> exact_apple_tool::Result<_> {
        device.install(&product)?;
        let (tree, pid) = device.launch(&product, "shop-search.json", &["--url", "/search"])?;
        device.stop(pid)?;
        Ok(tree)
    })();
    device.delete()?;
    let tree = result?;
    let session = &tree["sessions"][0];
    assert_eq!(session["refusal"], "");
    let entry = session["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["class"] == "SceneNativeViewContainer")
        .expect("Shop item-entry mounted");
    assert_eq!(entry["frame"][3], 44);
    assert!(entry["frame"][2].as_f64().unwrap() > 0.0);
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds a signed PDFKit framework and opens it on an owned iOS simulator"]
fn embedded_framework_drives_and_retires_a_pdf_view() -> exact_apple_tool::Result<()> {
    let app = tempfile::tempdir().unwrap();
    local_fixture::document(app.path(), "ios");
    run_native_panel(&app.path().join("app.contract"), "document")
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "launches a routed URL on an owned simulator and checks its first typed request"]
fn cold_protocol_link_reaches_the_routed_provider() -> exact_apple_tool::Result<()> {
    let app = tempfile::tempdir().unwrap();
    local_fixture::cold_route(app.path(), "ios");
    run_native_panel(&app.path().join("app.contract"), "protocol")
}

#[cfg(target_os = "macos")]
#[path = "support/ui.rs"]
mod xctest;

#[cfg(target_os = "macos")]
#[test]
#[ignore = "taps native settings cells on an owned iOS simulator"]
fn settings_rows_route_each_selection_once() -> exact_apple_tool::Result<()> {
    check_native_fixture(
        "settings-rows",
        "settings_rows/app.contract",
        "testSelectRows",
        include_str!("settings_rows/Observe.swift"),
    )
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "opens registered URLs in an installed iOS app and reopens its preferences"]
fn preference_links_survive_a_process_restart() -> exact_apple_tool::Result<()> {
    check_native_fixture(
        "diary-preferences",
        "diary_preferences/app.contract",
        "testLinksCommitPreferencesAcrossLaunch",
        include_str!("diary_preferences/Observe.swift"),
    )
}

#[cfg(target_os = "macos")]
fn check_native_fixture(
    name: &str,
    contract: &str,
    test: &str,
    source: &str,
) -> exact_apple_tool::Result<()> {
    use exact_apple_tool::{build, simulator::Simulator};
    let product = build::build_app_core_from(
        build::Options {
            simulator: true,
            development: false,
            reference: false,
        },
        name,
        &repo_root().join("apple/tool/tests").join(contract),
    )?;
    let mut device = Simulator::named(&format!("{name}-{}", std::process::id()))?;
    let result = device.install(&product).and_then(|()| {
        let source = source.replace("PRODUCT_IDENTIFIER", &product.identifier);
        xctest::run_xctest(&device, test, &source)
    });
    device.delete()?;
    result
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "links the native view fixture for Simulator"]
fn manifest_id_reaches_the_bundle_and_both_keychain_sections() -> exact_apple_tool::Result<()> {
    let source = repo_root().join("apple/tool/tests/diary_preferences/app.contract");
    let name = format!("diary-identity-{}", std::process::id());
    let product = exact_apple_tool::build::build_simulator_app(&name, &source)?;
    let id = "dev.exact.diary.preferences";
    assert_eq!(product.identifier, id);
    let plist = fs::read_to_string(product.bundle.join("Info.plist")).unwrap();
    assert!(plist.contains(&format!(
        "<key>CFBundleIdentifier</key><string>{id}</string>"
    )));
    let bytes = fs::read(&product.executable).unwrap();
    let commands = exact_apple_tool::sdk_tool(
        "xcrun",
        &exact_apple_tool::strings(&["otool", "-l", product.executable.to_str().unwrap()]),
    )?;
    let fields: Vec<_> = commands.split_whitespace().collect();
    for name in ["__entitlements", "__ents_der"] {
        let section = fields
            .windows(10)
            .find(|entry| entry[..4] == ["sectname", name, "segname", "__TEXT"])
            .unwrap_or_else(|| panic!("missing Simulator section {name}"));
        assert_eq!((section[6], section[8]), ("size", "offset"));
        let size = usize::from_str_radix(section[7].trim_start_matches("0x"), 16).unwrap();
        let offset = section[9].parse::<usize>().unwrap();
        let data = &bytes[offset..offset + size];
        assert_eq!(
            data.windows(id.len())
                .filter(|s| *s == id.as_bytes())
                .count(),
            2,
            "{name}"
        );
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "compares mounted UIKit fields, labels and switches on an owned simulator"]
fn first_layout_matches_native_fields_labels_and_switches() -> exact_apple_tool::Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(app.join("app.json"), r#"{"name":"Field","app":{"id":"dev.exact.field","name":"Field"},"modules":["field-panel"]}"#).unwrap();
    let source = app.join("app.contract");
    fs::write(
        &source,
        r#"component App:
  state name = "Towering Peaks"
  action edit(value: string):
    name = value
  view:
    main:
      column:
        text "00000000000000000000" white-space="pre"
        input value=name input=edit border="none" padding=16 aria-label="Padded"
        input value=name input=edit border="none" font-size=23 aria-label="Large"
        input value=name input=edit height=47 border="none" aria-label="Fixed"
        field-panel width=300 height=1
        row width=300 box-sizing="border-box" padding="20px 16px" gap=12 align-items="flex-start":
          column flex=1:
            text "Automatic"
          input type="checkbox" switch aria-label="Automatic"
        row width=300 box-sizing="border-box" padding="20px 16px" gap=12 align-items="flex-start":
          column flex=1:
            text "Explicit"
          input type="checkbox" switch width=63 aria-label="Explicit"
"#,
    )
    .unwrap();
    fs::write(app.join("modules/apple/FieldPanel.swift"), r#"import UIKit
let exactModule: ExactModule.Type = FieldModule.self
final class FieldModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    ["field-panel": ExactNativeFactory(for: FieldModule.self) { _, _, events in FieldProbe(events: events) }]
  }
}
final class ReferenceView: UIView {
  var mounted: (() -> Void)?
  override func didMoveToWindow() {
    super.didMoveToWindow()
    if window != nil, let mounted {
      self.mounted = nil
      DispatchQueue.main.async { mounted() }
    }
  }
}
final class FieldProbe: ExactNativeInstance {
  private let child = ReferenceView()
  override var view: UIView { child }
  override init(events: ExactNativeEvents) {
    super.init(events: events)
    child.mounted = { [weak self] in self?.check() }
  }
  private func check() {
    guard let window = child.window else { return }
    window.layoutIfNeeded()
    var fields = [UITextField]()
    var labels = [UILabel]()
    var switches = [CGRect]()
    func visit(_ view: UIView) {
      if let toggle = view as? UISwitch {
        switches.append(toggle.convert(toggle.bounds, to: child))
        return
      }
      if let field = view as? UITextField {
        if field.text == "Towering Peaks" { fields.append(field) }
        return
      }
      if let label = view as? UILabel, label.text == "00000000000000000000" { labels.append(label) }
      view.subviews.forEach(visit)
    }
    visit(window)
    fields.sort { $0.convert($0.bounds, to: window).minY < $1.convert($1.bounds, to: window).minY }
    var failures = [String]()
    if fields.count != 3 || labels.count != 1 { failures.append("fields \(fields.count), labels \(labels.count)") }
    for (index, field) in fields.enumerated() {
      let native = UITextField()
      native.borderStyle = .none
      native.font = field.font
      native.text = field.text
      let expected = index == 2 ? 47 : native.intrinsicContentSize.height + (index == 0 ? 32 : 0)
      if abs(field.bounds.height - expected) > 0.5 {
        failures.append("field \(index) height \(field.bounds.height) expected \(expected)")
      }
    }
    if let label = labels.first, abs(label.bounds.height - label.intrinsicContentSize.height) > 0.5 {
      failures.append("field measurement changed a label")
    }
    let fitted = UISwitch().sizeThatFits(.zero)
    switches.sort { $0.minY < $1.minY }
    if switches.count != 2 { failures.append("switches \(switches.count)") }
    for (frame, width) in zip(switches, [fitted.width, 63]) {
      let gap = child.bounds.maxX - frame.maxX
      let expected = 16 + (width - fitted.width) / 2
      if abs(gap - expected) > 0.5 { failures.append("switch gap \(gap) expected \(expected)") }
    }
    if let first = switches.first, abs(first.minY - child.bounds.maxY - 20) > 0.5 {
      failures.append("switch top \(first.minY) expected \(child.bounds.maxY + 20)")
    }
    let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    try? (failures.isEmpty ? "visible" : failures.joined(separator: ", ")).write(
      to: dir.appendingPathComponent("result"), atomically: true, encoding: .utf8)
  }
}
"#).unwrap();
    run_native_panel(&source, "field-metrics")
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "compares UIKit default Return with submission, Next and composition"]
fn plain_field_return_releases_only_its_own_keyboard() -> exact_apple_tool::Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Exit","app":{"id":"dev.exact.exit","name":"Exit"},"modules":["exit-panel"]}"#,
    )
    .unwrap();
    let source = app.join("app.contract");
    fs::write(
        &source,
        r#"component App:
  state name = "sample"
  action edit(value: string):
    name = value
  action submit:
    name = "submitted"
  view:
    main:
      column:
        input value=name input=edit enterkeyhint="enter" aria-label="Plain"
        input value=name input=edit enterkeyhint="next" aria-label="Next"
        input value=name input=edit submit=submit aria-label="Send"
        exit-panel width=1 height=1
"#,
    )
    .unwrap();
    fs::write(app.join("modules/apple/ExitPanel.swift"), r#"import UIKit
let exactModule: ExactModule.Type = ExitModule.self
final class ExitModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    ["exit-panel": ExactNativeFactory(for: ExitModule.self) { _, _, events in ExitProbe(events: events) }]
  }
}
final class ExitProbe: ExactNativeInstance {
  private let child = UIView()
  override var view: UIView { child }
  override init(events: ExactNativeEvents) {
    super.init(events: events)
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in self?.check() }
  }
  private func check() {
    guard let window = child.window else { return }
    var fields = [UITextField]()
    func visit(_ view: UIView) {
      if let field = view as? UITextField {
        if field.text == "sample" { fields.append(field) }
        return
      }
      view.subviews.forEach(visit)
    }
    visit(window)
    fields.sort { $0.convert($0.bounds, to: window).minY < $1.convert($1.bounds, to: window).minY }
    var failures = [String]()
    if fields.count == 3 {
      let plain = fields[0], next = fields[1], send = fields[2]
      if !plain.becomeFirstResponder() { failures.append("no focus") }
      plain.setMarkedText("候", selectedRange: NSRange(location: 1, length: 0))
      if plain.markedTextRange == nil { failures.append("no marked text") }
      plain.sendActions(for: .editingDidEndOnExit)
      if !plain.isFirstResponder { failures.append("interrupted composition") }
      plain.unmarkText()
      plain.sendActions(for: .editingDidEndOnExit)
      if plain.isFirstResponder { failures.append("plain Return kept focus") }
      if next.returnKeyType != .next || !next.becomeFirstResponder() { failures.append("no Next") }
      plain.sendActions(for: .editingDidEndOnExit)
      next.sendActions(for: .editingDidEndOnExit)
      if !next.isFirstResponder { failures.append("lost Next focus") }
      if !send.becomeFirstResponder() { failures.append("no submit focus") }
      send.sendActions(for: .editingDidEndOnExit)
      if !send.isFirstResponder { failures.append("overrode submit") }
    } else { failures.append("fields \(fields.count)") }
    let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    try? (failures.isEmpty ? "visible" : failures.joined(separator: ", ")).write(
      to: dir.appendingPathComponent("result"), atomically: true, encoding: .utf8)
  }
}
"#).unwrap();
    run_native_panel(&source, "field-exit")
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "compares mounted grouped symbols to their UIKit tint scope"]
fn grouped_leading_symbols_follow_their_tint_scope_and_preserve_authored_color(
) -> exact_apple_tool::Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Rows","app":{"id":"dev.exact.rows","name":"Rows"},"modules":["row-panel"]}"#,
    )
    .unwrap();
    let source = app.join("app.contract");
    fs::write(
        &source,
        r##"routes nav:
  home "/":
    first "/first"
    second "/second"
component App:
  state green = false
  action change:
    green = !green
  view:
    main accent-color=(green ? "#118844" : "#8844cc") navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationSplit="split" position="absolute" inset=0:
            list listStyle="inset-grouped" height=260:
              section:
                link href="/first" min-height=52:
                  image "symbol:sf/book.closed" testId="lead"
                  text "Books"
                  image "symbol:forward-chevron" testId="arrow"
                link href="/second" min-height=52:
                  image "symbol:sf/map" color="#cc4411" testId="explicit"
                  text "Map"
                  image "symbol:forward-chevron"
                link href="/second" min-height=52:
                  image "symbol:sf/map" width=15 height=14 testId="small"
                  text "Small"
            button "Change" press=change testId="change"
            row-panel width=1 height=1
"##,
    )
    .unwrap();
    fs::write(app.join("modules/apple/RowPanel.swift"), r#"import UIKit
let exactModule: ExactModule.Type = RowModule.self
final class RowModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    ["row-panel": ExactNativeFactory(for: RowModule.self) { _, _, events in RowProbe(events: events) }]
  }
}
final class RowProbe: ExactNativeInstance {
  private let child = UIView()
  override var view: UIView { child }
  override init(events: ExactNativeEvents) {
    super.init(events: events)
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { [weak self] in self?.check() }
  }
  private func check(_ phase: Int = 0) {
    guard let window = child.window else { return }
    var button: UIControl?
    var images = [String: UIImageView]()
    func visit(_ view: UIView) {
      if view.accessibilityIdentifier == "change" { button = view as? UIControl }
      if let image = view as? UIImageView, let name = view.accessibilityIdentifier {
        images[name] = image
      }
      view.subviews.forEach(visit)
    }
    visit(window)
    var failures = [String]()
    func matches(_ image: UIImageView, _ r: CGFloat, _ g: CGFloat, _ b: CGFloat) -> Bool {
      var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
      let tint = image.tintColor.resolvedColor(with: image.traitCollection)
      return tint.getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        && abs(red*255-r) < 1 && abs(green*255-g) < 1 && abs(blue*255-b) < 1 && alpha > 0.99
    }
    let lead = phase == 1 ? ("lead", 17, 136, 68) : ("lead", 136, 68, 204)
    for (id, r, g, b) in [lead, ("explicit", 204, 68, 17)] {
      guard let image = images[id], image.image != nil else { failures.append("missing \(id)"); continue }
      if !matches(image, CGFloat(r), CGFloat(g), CGFloat(b)) {
        let actual = image.tintColor.resolvedColor(with: image.traitCollection)
        failures.append("phase \(phase) \(id) got \(actual)")
      }
    }
    let cell = UIListContentConfiguration.cell()
    for (id, name) in [("lead", "book.closed"), ("explicit", "map")] {
      let expected = UIImageView(image: UIImage(systemName: name))
      expected.preferredSymbolConfiguration = cell.imageProperties.preferredSymbolConfiguration
      guard let icon = images[id] else { continue }
      if icon.intrinsicContentSize != expected.intrinsicContentSize || icon.clipsToBounds
        || icon.contentMode != .center
      {
        failures.append("\(id) measured \(icon.intrinsicContentSize), expected \(expected.intrinsicContentSize)")
      }
    }
    if let small = images["small"], let image = small.image {
      let standard = UIImageView(image: UIImage(systemName: "map"))
      if image.size != standard.image?.size || small.intrinsicContentSize != standard.intrinsicContentSize
        || small.contentMode != .scaleAspectFit || small.bounds.size != CGSize(width: 15, height: 14)
      { failures.append("authored symbol frame lost") }
    } else { failures.append("missing small symbol") }
    if let arrow = images["arrow"], arrow.image != nil {
      if matches(arrow, 136, 68, 204) || matches(arrow, 17, 136, 68) {
        failures.append("tinted disclosure")
      }
    } else { failures.append("missing disclosure") }
    if button == nil { failures.append("missing change button") }
    if failures.isEmpty, phase < 2 {
      button?.sendActions(for: .touchUpInside)
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [weak self] in self?.check(phase + 1) }
      return
    }
    let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    try? (failures.isEmpty ? "visible" : failures.joined(separator: ", ")).write(
      to: dir.appendingPathComponent("result"), atomically: true, encoding: .utf8)
  }
}
"#).unwrap();
    run_native_panel(&source, "grouped-symbols")
}
