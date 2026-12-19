#![cfg(target_os = "macos")]

//! Automated iOS compile, P9 zero-symbol, and Simulator UIKit runtime tests for
//! native pull-to-refresh (`UIRefreshControl` in `apple/refresh/RefreshHost.swift`).
//!
//! Verifies:
//! 1. Full iOS app builds (`build::compile_app_from`) for `<scroll refresh=... refreshing=...>`,
//!    `<list refresh=... refreshing=...>`, and `<scroll refreshing=...>` compile cleanly.
//! 2. Non-refresh (`apps/hello`) device + simulator release builds compile cleanly and link
//!    zero `RefreshHost` / `UIRefreshControl` / refresh hook symbols (`P9`).
//! 3. Live ephemeral iOS Simulator execution (`xcrun simctl spawn`) of the real production
//!    `apple/refresh/RefreshHost.swift` verifying attachment, P1 idempotence, unrelated `apply()`
//!    race safety, earlier `runPosted` turn isolation, double-pull deduplication, deferred
//!    `ExactRefreshControl.didMoveToWindow()` mount, departing navigation pop teardown, inert/disabled
//!    guards, recycle/detach cleanup, and W1 negative controls.

use exact_apple_tool::build::{self, Options};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct EphemeralSimulator {
    udid: String,
    _guard: std::sync::MutexGuard<'static, ()>,
}

static SIM_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Drop for EphemeralSimulator {
    fn drop(&mut self) {
        let _ = Command::new("xcrun")
            .args(["simctl", "shutdown", &self.udid])
            .output();
        let _ = Command::new("xcrun")
            .args(["simctl", "delete", &self.udid])
            .output();
    }
}

fn create_ephemeral_simulator() -> EphemeralSimulator {
    let guard = SIM_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let out = Command::new("xcrun")
        .args(["simctl", "list", "runtimes", "-j"])
        .output()
        .expect("xcrun simctl list runtimes");
    assert!(out.status.success(), "simctl list runtimes failed");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("runtimes json");
    let mut runtimes: Vec<&serde_json::Value> = json
        .get("runtimes")
        .and_then(|v| v.as_array())
        .expect("runtimes array")
        .iter()
        .filter(|rt| {
            rt.get("isAvailable")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
                && rt
                    .get("identifier")
                    .and_then(|v| v.as_str())
                    .is_some_and(|id| id.contains("SimRuntime.iOS-"))
        })
        .collect();
    runtimes.sort_by(|a, b| {
        let aid = a.get("identifier").and_then(|v| v.as_str()).unwrap_or("");
        let bid = b.get("identifier").and_then(|v| v.as_str()).unwrap_or("");
        bid.cmp(aid)
    });

    let mut chosen: Option<(String, String)> = None;
    for rt in runtimes {
        let Some(rt_id) = rt.get("identifier").and_then(|v| v.as_str()) else {
            continue;
        };
        if let Some(types) = rt.get("supportedDeviceTypes").and_then(|v| v.as_array()) {
            if let Some(dt) = types.iter().find_map(|d| {
                let id = d.get("identifier").and_then(|v| v.as_str())?;
                id.contains("iPhone").then_some(id.to_owned())
            }) {
                chosen = Some((rt_id.to_owned(), dt));
                break;
            }
        }
    }
    let (runtime, device_type) = chosen.expect("available iOS simulator runtime and iPhone type");
    let name = format!("pull-to-refresh-probe-{}", std::process::id());
    let created = Command::new("xcrun")
        .args(["simctl", "create", &name, &device_type, &runtime])
        .output()
        .expect("simctl create");
    assert!(
        created.status.success(),
        "simctl create failed: {}",
        String::from_utf8_lossy(&created.stderr)
    );
    let udid = String::from_utf8_lossy(&created.stdout).trim().to_owned();
    assert!(!udid.is_empty(), "simctl create returned empty UDID");
    let sim = EphemeralSimulator {
        udid: udid.clone(),
        _guard: guard,
    };
    let boot = Command::new("xcrun")
        .args(["simctl", "boot", &udid])
        .output()
        .expect("simctl boot");
    let already_booted = String::from_utf8_lossy(&boot.stderr)
        .contains("Unable to boot device in current state: Booted");
    assert!(
        boot.status.success() || already_booted,
        "simctl boot failed: {}",
        String::from_utf8_lossy(&boot.stderr)
    );
    let ready = Command::new("xcrun")
        .args(["simctl", "bootstatus", &udid, "-b"])
        .output()
        .expect("simctl bootstatus");
    assert!(ready.status.success(), "simctl bootstatus failed");
    sim
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn sim_sdk() -> String {
    let out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("xcrun iphonesimulator sdk path");
    assert!(out.status.success(), "missing iphonesimulator SDK");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn sim_target() -> String {
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    format!("{arch}-apple-ios16.0-simulator")
}

fn compile_contract(name: &str, source: &str) -> exact_apple_tool::Result<()> {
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
    )
}

const FORBIDDEN_P9_SYMBOLS: &[&str] = &[
    "RefreshHost",
    "UIRefreshControl",
    "didMoveToWindow",
    "refreshFaceHook",
    "flushPendingBeginRefreshingHook",
    "beginRefreshPostedTurnHook",
    "reconcileRefreshHost",
    "retireRefreshHook",
    "resetRecycledRefreshHook",
    "closeRefreshHost",
];

#[test]
fn ios_pull_to_refresh_contracts_compile_cleanly() {
    compile_contract(
        "pull-to-refresh-scroll",
        r#"component App
  state busy = false
  state count = 0
  action onRefresh
    count = count + 1
    busy = true
  action done
    busy = false
  view
    column
      scroll refresh=onRefresh refreshing=busy height=320
        text `${count}`
      button press=done
        text "Done"
"#,
    )
    .expect("<scroll refresh=... refreshing=...> iOS app must compile");

    compile_contract(
        "pull-to-refresh-list",
        r#"component App
  state busy = false
  state items = ["Alpha", "Beta"]
  action onRefresh
    busy = true
  view
    list refresh=onRefresh refreshing=busy height=320
      for item in items key=item
        text item
"#,
    )
    .expect("<list refresh=... refreshing=...> iOS app must compile");

    compile_contract(
        "pull-to-refresh-prop-only",
        r#"component App
  state busy = false
  view
    scroll refreshing=busy height=320
      text "Spinner"
"#,
    )
    .expect("<scroll refreshing=...> iOS app must compile");
}

const P9_STUB_SWIFT: &str = r#"
import UIKit

@inline(__always) private func closeRefreshHost<V>(_ view: V) {}
@inline(__always) private func refreshFaceHook<V>(_ view: V, _ id: UInt32) {}
@MainActor @inline(__always) private func flushPendingBeginRefreshingHook<V>(_ view: V) {}
@MainActor @inline(__always) private func beginRefreshPostedTurnHook<V>(_ view: V) -> UInt64 { 0 }
@MainActor @inline(__always) private func reconcileRefreshHost<V>(_ view: V, _ turn: UInt64) {}
@inline(__always) private func retireRefreshHook<V>(_ view: V, _ id: UInt32, _ child: UIView, _ keepingDisplay: Bool) {}
@inline(__always) private func resetRecycledRefreshHook<V>(_ view: V, _ id: UInt32, _ child: UIView) {}

public final class PlainSessionView: UIView {
  @MainActor public func runApply(_ id: UInt32, _ child: UIView) {
    refreshFaceHook(self, id)
    flushPendingBeginRefreshingHook(self)
    let turn = beginRefreshPostedTurnHook(self)
    reconcileRefreshHost(self, turn)
    retireRefreshHook(self, id, child, false)
    resetRecycledRefreshHook(self, id, child)
    closeRefreshHost(self)
  }
}
"#;

#[test]
fn ios_non_refresh_hello_compile_and_p9_zero_symbols() {
    // 1. Compile the real non-refresh `apps/hello` release product for both device and simulator,
    //    then audit the emitted `ExactHello.o` object with `nm` for zero refresh symbols (P9).
    for (label, simulator, out_subdir) in [
        ("hello_device_release", false, "device-hello-release"),
        ("hello_simulator_release", true, "simulator-hello-release"),
    ] {
        build::compile_app(
            Options {
                simulator,
                development: false,
                reference: false,
            },
            "hello",
        )
        .unwrap_or_else(|e| panic!("{label} must compile cleanly without refresh: {e:?}"));
        let obj = build::product_directory("compile-only")
            .join(out_subdir)
            .join("ExactHello.o");
        assert!(obj.is_file(), "{label} did not emit {}", obj.display());
        let nm = Command::new("xcrun")
            .args(["nm", obj.to_str().unwrap()])
            .output()
            .expect("nm ExactHello.o");
        assert!(nm.status.success(), "nm failed on {}", obj.display());
        let syms = String::from_utf8_lossy(&nm.stdout);
        for forbidden in FORBIDDEN_P9_SYMBOLS {
            assert!(
                !syms.contains(forbidden),
                "P9 violation in {label}: refresh symbol `{forbidden}` leaked into {}",
                obj.display()
            );
        }
    }

    // 2. Standalone `-Osize -whole-module-optimization` stub check confirming every hook vanishes.
    let sdk = sim_sdk();
    let triple = sim_target();
    let tmp = tempfile::tempdir().expect("tempdir");
    let p9_stub = tmp.path().join("P9Stub.swift");
    let p9_obj = tmp.path().join("P9Stub.o");
    fs::write(&p9_stub, P9_STUB_SWIFT).unwrap();
    let p9_out = Command::new("xcrun")
        .args([
            "swiftc",
            "-parse-as-library",
            "-swift-version",
            "5",
            "-Osize",
            "-whole-module-optimization",
            "-sdk",
            &sdk,
            "-target",
            &triple,
            "-emit-object",
            "-o",
            p9_obj.to_str().unwrap(),
            p9_stub.to_str().unwrap(),
        ])
        .output()
        .expect("compile P9 refresh object");
    assert!(
        p9_out.status.success(),
        "P9 compile failed:\n{}",
        String::from_utf8_lossy(&p9_out.stderr)
    );
    let nm_all = Command::new("xcrun")
        .args(["nm", p9_obj.to_str().unwrap()])
        .output()
        .expect("nm P9 object");
    let syms = String::from_utf8_lossy(&nm_all.stdout);
    for forbidden in FORBIDDEN_P9_SYMBOLS {
        assert!(
            !syms.contains(forbidden),
            "P9 violation: unused refresh symbol `{forbidden}` linked into non-refresh build"
        );
    }
}

const REFRESH_HARNESS_SWIFT: &str = r#"
import Foundation
import UIKit

enum SceneTable: UInt32 {
  case refresh = 1
}

enum SceneFlag {
  static let disabled: UInt32 = 1 << 2
}

enum SceneNativeEvent: UInt32 {
  case refresh = 28
}

struct ExactSceneHeader {
  var session: UInt64 = 1
  var revision: UInt64 = 1
  var generation: UInt64 = 1
}

struct ExactSceneNode {
  var node: UInt32
  var generation: UInt32
  var flags: UInt32 = 0
}

struct ExactSceneRefresh {
  var node: UInt32
  var flags: UInt32
}

struct ExactSceneTarget {
  var revision: UInt64
  var node: UInt32
  var generation: UInt32
}

struct NativeTarget {
  var target: ExactSceneTarget
}

final class Snapshot {
  var header = ExactSceneHeader()
  var nodes: [UInt32: ExactSceneNode] = [:]
  var refreshes: [UInt32: ExactSceneRefresh] = [:]
  var inertNodes: Set<UInt32> = []

  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func inert(_ id: UInt32) -> Bool { inertNodes.contains(id) }

  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .refresh:
      return refreshes[id] as? T
    }
  }

  func nativeTarget(_ id: UInt32) -> NativeTarget? {
    guard let n = node(id) else { return nil }
    return NativeTarget(
      target: ExactSceneTarget(revision: header.revision, node: id, generation: n.generation))
  }
}

final class SessionView: UIView {
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var acknowledgement: CFRunLoopObserver? = nil
  var postedEvents: [(UInt32, UInt32, UInt64, SceneNativeEvent)] = []
  var onNativeInput: ((NativeTarget, SceneNativeEvent) -> Bool)?
  var deferredPostedTurns: [() -> Void] = []
  var holdPostedTurns: Bool = false

  func simulateApply(_ ids: [UInt32]) {
    // Mirrors SessionView.take() -> apply(): acknowledgement is nil while apply runs!
    acknowledgement = nil
    for id in ids { syncRefresh(id) }
    flushPendingBeginRefreshing()
  }

  func schedulePostedTurn(_ body: @escaping () -> Void = {}) {
    let turn = beginRefreshPostedTurn()
    let run = { [weak self] in
      guard let self else { return }
      body()
      self.reconcileRefresh(completedTurn: turn)
    }
    if holdPostedTurns {
      deferredPostedTurns.append(run)
    } else {
      DispatchQueue.main.async(execute: run)
    }
  }

  @discardableResult func nativeInput(
    _ input: NativeTarget, _ kind: SceneNativeEvent, request: UInt64 = 0, value: String = "",
    reportError: Bool = true
  ) -> Bool {
    postedEvents.append((input.target.node, input.target.generation, input.target.revision, kind))
    let accepted = onNativeInput?(input, kind) ?? true
    guard accepted else { return false }
    schedulePostedTurn()
    return true
  }
}

func fail(_ message: String) -> Never {
  fputs("FAIL: \(message)\n", stderr)
  exit(1)
}

func check(_ condition: Bool, _ message: String) {
  if !condition { fail(message) }
}

func drainMainQueue() {
  RunLoop.main.run(until: Date().addingTimeInterval(0.05))
}

@MainActor
func triggerValueChanged(_ control: UIRefreshControl) {
  for target in control.allTargets {
    guard let obj = target as? NSObject,
      let names = control.actions(forTarget: target, forControlEvent: .valueChanged)
    else { continue }
    for name in names {
      _ = obj.perform(Selector(name), with: control)
    }
  }
}

@main
struct PullToRefreshProbe {
  @MainActor
  static func main() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let rootVC = UIViewController()
    let session = SessionView(frame: window.bounds)
    rootVC.view = session
    window.rootViewController = rootVC
    window.isHidden = false
    let snap = session.snapshot!
    let dummyAck = CFRunLoopObserverCreateWithHandler(
      nil, CFRunLoopActivity.beforeWaiting.rawValue, false, 0
    ) { _, _ in }!

    // 1. Attach UIRefreshControl to UIScrollView, skip UITextView and plain UIView.
    let scroll = UIScrollView(frame: CGRect(x: 0, y: 0, width: 390, height: 400))
    scroll.contentSize = CGSize(width: 390, height: 800)
    scroll.alwaysBounceVertical = false
    session.addSubview(scroll)
    let textView = UITextView(frame: CGRect(x: 0, y: 0, width: 200, height: 80))
    session.addSubview(textView)
    let plainView = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 80))
    session.addSubview(plainView)
    window.layoutIfNeeded()

    session.views[1] = scroll
    session.views[2] = textView
    session.views[3] = plainView
    snap.nodes[1] = ExactSceneNode(node: 1, generation: 7, flags: 0)
    snap.nodes[2] = ExactSceneNode(node: 2, generation: 1, flags: 0)
    snap.nodes[3] = ExactSceneNode(node: 3, generation: 1, flags: 0)
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b10)
    snap.refreshes[2] = ExactSceneRefresh(node: 2, flags: 0b10)
    snap.refreshes[3] = ExactSceneRefresh(node: 3, flags: 0b10)

    session.simulateApply([1, 2, 3])

    guard let control = scroll.refreshControl else {
      fail("expected UIRefreshControl attached to UIScrollView")
    }
    check(scroll.alwaysBounceVertical, "expected alwaysBounceVertical enabled while attached")
    check(!control.isRefreshing, "initial flags=0b10 must not start refreshing")
    check(textView.refreshControl == nil, "UITextView must never get UIRefreshControl")

    // 2. P1: repeated sync with unchanged flags keeps identical UIRefreshControl instance.
    session.simulateApply([1])
    check(scroll.refreshControl === control, "unchanged sync must reuse exact UIRefreshControl")
    check(!control.isRefreshing, "unchanged sync must remain idle")

    // 3. Regression (Finding 2): unrelated apply() with acknowledgement == nil AND an earlier
    //    queued runPosted turn between .valueChanged and the pull's own runPosted MUST NOT
    //    cancel the spinner, AND rapid double pulls must deduplicate!
    session.holdPostedTurns = true
    session.deferredPostedTurns.removeAll()
    session.schedulePostedTurn() // Earlier unrelated scroll/timer runPosted queued before pull.
    session.onNativeInput = { _, _ in true }
    control.beginRefreshing()
    check(control.isRefreshing, "simulated pull should be refreshing")
    triggerValueChanged(control)

    // Rapid second pull while awaitingPullTurn must be deduplicated without cancelling spinner.
    triggerValueChanged(control)
    check(session.postedEvents.count == 1, "expected 1 refresh event after rapid double pull")
    let ev = session.postedEvents[0]
    check(ev.0 == 1 && ev.1 == 7 && ev.2 == 1 && ev.3 == .refresh, "wrong NativeTarget or kind")

    // Unrelated apply() runs with acknowledgement == nil before runPosted executes.
    session.simulateApply([1])
    check(
      control.isRefreshing,
      "unrelated apply() with acknowledgement == nil between .valueChanged and runPosted must keep spinner alive"
    )

    // Earlier unrelated runPosted turn finishes BEFORE the pull's own runPosted turn.
    let earlierTurn = session.deferredPostedTurns.removeFirst()
    earlierTurn()
    check(
      control.isRefreshing,
      "earlier runPosted completing before pull turn must keep spinner alive"
    )

    // Post-ack settle before pull's own runPosted also must not cancel spinner.
    session.reconcileRefresh(completedTurn: 0)
    check(control.isRefreshing, "pre-pull post-ack reconcile must keep spinner alive")

    // Now the pull's own runPosted executes and lands refreshing=true (flags=0b11).
    let pullTurn = session.deferredPostedTurns.removeFirst()
    snap.header.revision = 2
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b11)
    session.simulateApply([1])
    session.acknowledgement = dummyAck
    pullTurn()
    session.acknowledgement = nil
    session.reconcileRefresh(completedTurn: 0)
    check(control.isRefreshing, "refreshing=true must keep control.isRefreshing == true")

    // Pull while entry.refreshing == true must also deduplicate without posting.
    triggerValueChanged(control)
    check(session.postedEvents.count == 1, "pull while already refreshing must not dispatch duplicate")

    // Handler finishes: refreshing transitions true -> false (flags=0b10).
    snap.header.revision = 3
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b10)
    session.simulateApply([1])
    check(!control.isRefreshing, "refreshing=false must end refreshing")

    // 4. Sync/no-op handler (never flips refreshing=true): stays alive across unrelated apply()
    //    with acknowledgement == nil, then auto-ends once its own runPosted settles.
    session.postedEvents.removeAll()
    session.deferredPostedTurns.removeAll()
    session.acknowledgement = nil
    control.beginRefreshing()
    triggerValueChanged(control)
    check(session.postedEvents.count == 1, "expected 1 refresh event for sync pull")
    session.simulateApply([1])
    check(control.isRefreshing, "sync pull must stay alive across unrelated apply() before runPosted")
    let syncTurn = session.deferredPostedTurns.removeFirst()
    syncTurn()
    check(!control.isRefreshing, "sync pull that leaves refreshing=false must auto-end after runPosted")

    // Also test automatic DispatchQueue.main.async settlement when not held.
    session.holdPostedTurns = false
    session.postedEvents.removeAll()
    control.beginRefreshing()
    triggerValueChanged(control)
    check(session.postedEvents.count == 1, "expected 1 refresh event for async-queued sync pull")
    drainMainQueue()
    check(!control.isRefreshing, "async-queued sync pull must auto-end after runPosted settles")

    // 5. Programmatic refreshing: false -> true -> false.
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b11)
    session.simulateApply([1])
    check(control.isRefreshing, "programmatic refreshing=true must begin refreshing")
    session.simulateApply([1])
    check(control.isRefreshing && scroll.refreshControl === control, "repeated true sync is P1 no-op")
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b10)
    session.simulateApply([1])
    check(!control.isRefreshing, "programmatic refreshing=false must end refreshing")

    // 6. Inert and disabled guards drop .valueChanged; when idle (0b10) end refreshing,
    //    when active (0b11) preserve control.isRefreshing == true.
    session.postedEvents.removeAll()
    snap.inertNodes.insert(1)
    control.beginRefreshing()
    triggerValueChanged(control)
    check(session.postedEvents.isEmpty, "inert scroll must not post refresh event")
    check(!control.isRefreshing, "inert idle scroll must end refreshing")

    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b11)
    session.simulateApply([1])
    check(control.isRefreshing, "inert scroll with 0b11 must start refreshing")
    triggerValueChanged(control)
    check(session.postedEvents.isEmpty, "inert 0b11 scroll must not post refresh event")
    check(control.isRefreshing, "inert 0b11 .valueChanged must preserve control.isRefreshing == true")
    snap.inertNodes.remove(1)
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b10)
    session.simulateApply([1])
    check(!control.isRefreshing, "returning 0b11 -> 0b10 must end refreshing")

    snap.nodes[1] = ExactSceneNode(node: 1, generation: 7, flags: SceneFlag.disabled)
    control.beginRefreshing()
    triggerValueChanged(control)
    check(session.postedEvents.isEmpty, "disabled scroll must not post refresh event")
    check(!control.isRefreshing, "disabled idle scroll must end refreshing")

    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b11)
    session.simulateApply([1])
    check(control.isRefreshing, "disabled scroll with 0b11 must start refreshing")
    triggerValueChanged(control)
    check(session.postedEvents.isEmpty, "disabled 0b11 scroll must not post refresh event")
    check(control.isRefreshing, "disabled 0b11 .valueChanged must preserve control.isRefreshing == true")
    snap.nodes[1] = ExactSceneNode(node: 1, generation: 7, flags: 0)
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b10)
    session.simulateApply([1])

    // 7. Row removal clears scroll.refreshControl, removes target, and restores alwaysBounceVertical.
    snap.refreshes.removeValue(forKey: 1)
    session.simulateApply([1])
    check(scroll.refreshControl == nil, "row removal must clear scroll.refreshControl")
    check(control.allTargets.isEmpty, "row removal must remove .valueChanged target")
    check(!scroll.alwaysBounceVertical, "row removal must restore alwaysBounceVertical")

    // Dismissal can change in either direction while refresh owns the drag.
    for mode: UIScrollView.KeyboardDismissMode in [.onDrag, .none] {
      snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b10)
      session.simulateApply([1])
      scroll.keyboardDismissMode = mode
      snap.refreshes.removeValue(forKey: 1)
      session.simulateApply([1])
      check(scroll.alwaysBounceVertical == (mode != .none), "stale bounce after refresh removal")
    }

    // 8. Handler-less refreshing=true -> false attaches while busy and detaches when idle.
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b01)
    session.simulateApply([1])
    guard let propControl = scroll.refreshControl else {
      fail("handler-less refreshing=true must attach UIRefreshControl")
    }
    check(propControl.isRefreshing, "handler-less refreshing=true must start refreshing")
    session.postedEvents.removeAll()
    triggerValueChanged(propControl)
    check(session.postedEvents.isEmpty, "handler-less row must never post refresh event")
    check(
      propControl.isRefreshing,
      "handler-less 0b01 .valueChanged must preserve control.isRefreshing == true"
    )
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b00)
    session.simulateApply([1])
    check(scroll.refreshControl == nil, "handler-less flags=0b00 must clear scroll.refreshControl")

    // 9. Initial-mount refreshing=true synced before addSubview starts refreshing on flush.
    let preMountScroll = UIScrollView(frame: CGRect(x: 0, y: 0, width: 390, height: 300))
    preMountScroll.contentSize = CGSize(width: 390, height: 600)
    session.views[4] = preMountScroll
    snap.nodes[4] = ExactSceneNode(node: 4, generation: 1, flags: 0)
    snap.refreshes[4] = ExactSceneRefresh(node: 4, flags: 0b11)
    session.syncRefresh(4)
    guard let preMountControl = preMountScroll.refreshControl else {
      fail("pre-mount sync must attach UIRefreshControl")
    }
    session.addSubview(preMountScroll)
    window.layoutIfNeeded()
    session.flushPendingBeginRefreshing()
    check(preMountControl.isRefreshing, "flushPendingBeginRefreshing must beginRefreshing after mount")
    session.retireRefresh(4, preMountScroll, keepingDisplay: false)
    check(preMountScroll.refreshControl == nil, "retire preMountScroll must clear refreshControl")

    // 10. Regression (Finding 2 / P9): deferred window attachment flushes stranded
    //     pendingBeginRefreshing via ExactRefreshControl.didMoveToWindow() without another apply()
    //     and without needing SessionView.didMoveToWindow().
    let detachedSession = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 400))
    let deferredScroll = UIScrollView(frame: CGRect(x: 0, y: 0, width: 390, height: 300))
    deferredScroll.contentSize = CGSize(width: 390, height: 600)
    detachedSession.addSubview(deferredScroll)
    detachedSession.views[10] = deferredScroll
    detachedSession.snapshot!.nodes[10] = ExactSceneNode(node: 10, generation: 1, flags: 0)
    detachedSession.snapshot!.refreshes[10] = ExactSceneRefresh(node: 10, flags: 0b11)
    detachedSession.simulateApply([10])
    guard let deferredControl = deferredScroll.refreshControl else {
      fail("detached session sync must attach UIRefreshControl")
    }
    check(!deferredControl.isRefreshing, "scroll without window must defer beginRefreshing")
    // Now attach detachedSession to the live window -> triggers ExactRefreshControl.didMoveToWindow().
    session.addSubview(detachedSession)
    window.layoutIfNeeded()
    check(
      deferredControl.isRefreshing,
      "ExactRefreshControl.didMoveToWindow() must flush stranded pendingBeginRefreshing"
    )
    detachedSession.detachRefreshHost()
    detachedSession.removeFromSuperview()

    // 11. Regression (Finding 6): departing navigation pop removes target-action immediately
    //     but preserves scroll.refreshControl and alwaysBounceVertical (no mid-pop inset jump).
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b10)
    session.simulateApply([1])
    guard let departingControl = scroll.refreshControl else {
      fail("reattached before departing retire")
    }
    session.retireRefresh(1, scroll, keepingDisplay: true)
    check(departingControl.allTargets.isEmpty, "departing retire must remove .valueChanged target")
    check(
      scroll.refreshControl === departingControl,
      "departing retire must preserve scroll.refreshControl during pop transition"
    )
    check(
      scroll.alwaysBounceVertical,
      "departing retire must preserve alwaysBounceVertical during pop transition"
    )
    scroll.refreshControl = nil
    scroll.alwaysBounceVertical = false

    // 12. Non-departing retireRefresh clears control and restores alwaysBounceVertical.
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b10)
    session.simulateApply([1])
    check(scroll.refreshControl != nil, "reattached before retire")
    session.retireRefresh(1, scroll, keepingDisplay: false)
    check(scroll.refreshControl == nil, "retireRefresh must clear scroll.refreshControl")
    check(!scroll.alwaysBounceVertical, "retireRefresh must restore alwaysBounceVertical")

    // 13. resetRecycledRefresh clears control even across recycled node id.
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b10)
    session.simulateApply([1])
    check(scroll.refreshControl != nil, "reattached before recycle")
    session.resetRecycledRefresh(99, scroll)
    check(scroll.refreshControl == nil, "resetRecycledRefresh must clear scroll.refreshControl")

    // 14. detachRefreshHost clears control and removes session-scoped associated object.
    snap.refreshes[1] = ExactSceneRefresh(node: 1, flags: 0b10)
    session.simulateApply([1])
    check(scroll.refreshControl != nil, "reattached before detach")
    check(RefreshHost.attached(to: session) != nil, "host should be attached")
    session.detachRefreshHost()
    check(scroll.refreshControl == nil, "detachRefreshHost must clear scroll.refreshControl")
    check(!scroll.alwaysBounceVertical, "detachRefreshHost must restore alwaysBounceVertical")
    check(RefreshHost.attached(to: session) == nil, "detachRefreshHost must clear associated object")

    print("PULL_TO_REFRESH_RUNTIME_PASSED")
  }
}
"#;

#[test]
#[ignore = "requires macOS iOS Simulator runtime"]
fn ios_pull_to_refresh_runtime_probe() {
    let root = repo_root();
    let refresh_host_path = root.join("apple/refresh/RefreshHost.swift");
    let refresh_host_src = fs::read_to_string(&refresh_host_path).expect("read RefreshHost.swift");
    let sdk = sim_sdk();
    let triple = sim_target();
    let tmp = tempfile::tempdir().expect("tempdir");

    let harness_path = tmp.path().join("Harness.swift");
    fs::write(&harness_path, REFRESH_HARNESS_SWIFT).unwrap();

    let compile = |host_src: &str, name: &str| -> PathBuf {
        let host_path = tmp.path().join(format!("{name}_RefreshHost.swift"));
        let bin_path = tmp.path().join(name);
        fs::write(&host_path, host_src).unwrap();
        let out = Command::new("xcrun")
            .args([
                "swiftc",
                "-parse-as-library",
                "-swift-version",
                "5",
                "-sdk",
                &sdk,
                "-target",
                &triple,
                host_path.to_str().unwrap(),
                harness_path.to_str().unwrap(),
                "-o",
                bin_path.to_str().unwrap(),
            ])
            .output()
            .expect("compile pull-to-refresh probe");
        assert!(
            out.status.success(),
            "swiftc failed for {name}:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        bin_path
    };

    let bin = compile(&refresh_host_src, "pull_to_refresh_fix");

    // W1 seed 1: dropping nativeInput delivery must fail the probe.
    let seeded_no_post = refresh_host_src.replacen(
        "let posted = session.nativeInput(target, .refresh, reportError: false)",
        "let posted = false",
        1,
    );
    assert_ne!(
        seeded_no_post, refresh_host_src,
        "W1 post anchor must exist"
    );
    let bin_no_post = compile(&seeded_no_post, "pull_to_refresh_seeded_no_post");

    // W1 seed 2: dropping scroll.refreshControl = nil in teardown must fail the probe.
    let seeded_no_teardown =
        refresh_host_src.replacen("scroll.refreshControl = nil", "let _ = scroll", 1);
    assert_ne!(
        seeded_no_teardown, refresh_host_src,
        "W1 teardown anchor must exist"
    );
    let bin_no_teardown = compile(&seeded_no_teardown, "pull_to_refresh_seeded_no_teardown");

    // W1 seed 3: dropping the rapid double-pull dedup guard must fail the probe.
    let seeded_no_dedup = refresh_host_src.replacen(
        "guard !entry.awaitingPullTurn, !entry.refreshing else { return }",
        "",
        1,
    );
    assert_ne!(
        seeded_no_dedup, refresh_host_src,
        "W1 dedup anchor must exist"
    );
    let bin_no_dedup = compile(&seeded_no_dedup, "pull_to_refresh_seeded_no_dedup");

    let sim = create_ephemeral_simulator();
    let run = |path: &Path| {
        Command::new("xcrun")
            .args(["simctl", "spawn", &sim.udid, path.to_str().unwrap()])
            .output()
            .expect("simctl spawn")
    };

    let res = run(&bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("PULL_TO_REFRESH_RUNTIME_PASSED"),
        "pull_to_refresh runtime probe failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );

    let res_no_post = run(&bin_no_post);
    assert!(
        !res_no_post.status.success(),
        "W1 seeded RefreshHost without nativeInput MUST fail"
    );
    assert!(
        String::from_utf8_lossy(&res_no_post.stderr).contains("expected 1 refresh event"),
        "unexpected no-post stderr: {}",
        String::from_utf8_lossy(&res_no_post.stderr)
    );

    let res_no_teardown = run(&bin_no_teardown);
    assert!(
        !res_no_teardown.status.success(),
        "W1 seeded RefreshHost without teardown MUST fail"
    );
    assert!(
        String::from_utf8_lossy(&res_no_teardown.stderr)
            .contains("row removal must clear scroll.refreshControl"),
        "unexpected no-teardown stderr: {}",
        String::from_utf8_lossy(&res_no_teardown.stderr)
    );

    let res_no_dedup = run(&bin_no_dedup);
    assert!(
        !res_no_dedup.status.success(),
        "W1 seeded RefreshHost without double-pull dedup guard MUST fail"
    );
    assert!(
        String::from_utf8_lossy(&res_no_dedup.stderr)
            .contains("expected 1 refresh event after rapid double pull"),
        "unexpected no-dedup stderr: {}",
        String::from_utf8_lossy(&res_no_dedup.stderr)
    );
}
