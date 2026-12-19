use super::*;
use crate::build::swift_hooks::row_raster::IBEX_CARRIER_C_HEADER;
use crate::build::swift_hooks::SwiftHooks;

fn sample_plan() -> exact_plan::Plan {
    contract::compile(
        r#"type Done = { ok: bool }
component App:
  resource r1 = refreshVehicle() as shape bool else empty()
  resource r2 = refreshWeather() as shape string else empty()
  resource r3 = drainOutbox() as shape bool else empty()
  resource r4 = withParam(1) as shape bool else empty()
  resource r5 = returnsRecord() as shape Done else empty()
  view:
    column:
      text (r1 ? "a" : "b")
      text r2
      text (r3 ? "c" : "d")
      text (r4 ? "e" : "f")
      text (r5.ok ? "g" : "h")
"#,
    )
    .unwrap()
}

fn sample_ibc(js: &str) -> Vec<u8> {
    exact_js_ibex_compile::compile_module("app.bundle.mjs", js)
        .expect("compile sample .ibc")
        .bytes
}

fn valid_sample_ibc() -> Vec<u8> {
    sample_ibc(
        "export function refreshVehicle() { return true; }\n\
         export function refreshWeather() { return 'done'; }\n\
         export function drainOutbox() { return true; }\n",
    )
}

#[test]
fn plain_apps_emit_no_background_delegate_hooks() {
    let mut out = String::new();
    SwiftHooks::default().emit(&mut out);
    assert!(!out.contains("import BackgroundTasks"));
    assert!(!out.contains("import ExactBackgroundAdapter"));
    assert!(!out.contains("didFinishLaunchingWithOptions"));
    assert!(!out.contains("exactDeclaredBackgroundTasks"));
    assert!(!out.contains("exactStartBackgroundHost"));
}

#[test]
fn declared_tasks_deduplicate_physical_slots_and_emit_pre_scene_hook() {
    let plan = sample_plan();
    let mut manifest = contract::Manifest::default();
    manifest.json = serde_json::json!({
        "background_tasks": [
            { "id": "vehicle", "kind": "refresh", "handler": "refreshVehicle" },
            { "id": "weather", "kind": "refresh", "handler": "refreshWeather" },
            {
                "id": "outbox",
                "kind": "processing",
                "handler": "drainOutbox",
                "constraints": { "network": "connected", "ios": { "requiresExternalPower": true } }
            }
        ]
    });
    let ibc = valid_sample_ibc();
    let tasks = prepare("com.example.dash", &manifest, &plan, Some(&ibc), false).unwrap();
    let mut out = String::new();
    SwiftHooks {
        ibex_carrier: true,
        background_tasks: tasks,
        ..SwiftHooks::default()
    }
    .emit(&mut out);
    assert!(out.contains("import BackgroundTasks"));
    assert!(out.contains("import ExactBackgroundAdapter"));
    assert!(out.contains("exactStartBackgroundHost("));
    assert!(out.contains("exact_ibex_carrier_call("));
    assert!(out.contains("exact_ibex_carrier_error("));
    assert!(out.contains("invokeHandler: { name, _ in exactInvokeBundledBackgroundHandler(name) }"));
    assert!(out.contains("extension AppDelegate {"));
    assert!(out.contains("didFinishLaunchingWithOptions"));
    assert!(out.contains("(id: \"vehicle\", handler: \"refreshVehicle\", slotIdentifier: \"com.example.dash.refresh\""));
    assert!(out.contains("(id: \"weather\", handler: \"refreshWeather\", slotIdentifier: \"com.example.dash.refresh\""));
    assert!(out.contains("(id: \"outbox\", handler: \"drainOutbox\", slotIdentifier: \"com.example.dash.processing.network-power\""));
}

#[cfg(target_os = "macos")]
#[test]
fn emitted_background_hook_typechecks_against_ios_simulator_sdk_embedded_and_separate() {
    let sdk_out = std::process::Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("invoke xcrun --show-sdk-path");
    assert!(sdk_out.status.success());
    let sdk = String::from_utf8_lossy(&sdk_out.stdout).trim().to_string();
    let plan = sample_plan();
    let mut manifest = contract::Manifest::default();
    manifest.json = serde_json::json!({
        "background_tasks": [
            { "id": "vehicle", "kind": "refresh", "handler": "refreshVehicle" },
            { "id": "outbox", "kind": "processing", "handler": "drainOutbox" }
        ]
    });
    let ibc = valid_sample_ibc();
    let tasks = prepare("com.example.dash", &manifest, &plan, Some(&ibc), false).unwrap();

    std::thread::scope(|scope| {
        let handles: Vec<_> = [false, true]
            .into_iter()
            .map(|separate| {
                let sdk = &sdk;
                let tasks = &tasks;
                scope.spawn(move || {
                    let dir = std::env::temp_dir().join(format!(
                        "exact-bg-hook-tc-{}-{}",
                        std::process::id(),
                        separate
                    ));
                    let _ = fs::remove_dir_all(&dir);
                    fs::create_dir_all(&dir).unwrap();

                    let mut args = Vec::new();
                    let mut link = Vec::new();
                    attach(
                        &dir,
                        sdk,
                        "arm64-apple-ios17.0-simulator",
                        &dir,
                        false,
                        &mut args,
                        separate.then_some(&mut link),
                    )
                    .expect("build ExactModules and ExactBackgroundAdapter");
                    if separate {
                        assert!(link.iter().any(|s| s == "-lExactBackgroundAdapter"));
                        assert!(dir
                            .join("HostSDK/ExactBackgroundAdapter/ExactBackgroundAdapter.swiftmodule")
                            .is_file());
                        assert!(dir.join("ExactModules.swiftinterface").is_file());
                        let _ = fs::remove_file(dir.join("ExactModules.swiftmodule"));
                    }

                    let bridge = dir.join("Bridge.h");
                    fs::write(
                        &bridge,
                        format!(
                            "#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n{IBEX_CARRIER_C_HEADER}"
                        ),
                    )
                    .unwrap();
                    let mut swift = String::from(
                        "import Foundation\nimport UIKit\n\
                         final class AppDelegate: UIResponder, UIApplicationDelegate {}\n\
                         func loadBundledPlan() throws -> Data { Data() }\n",
                    );
                    emit_hooks(&mut swift, tasks);
                    let file = dir.join("Links.swift");
                    fs::write(&file, &swift).unwrap();
                    let mut cmd = std::process::Command::new("xcrun");
                    cmd.args([
                        "--sdk",
                        "iphonesimulator",
                        "swiftc",
                        "-sdk",
                        sdk,
                        "-target",
                        "arm64-apple-ios17.0-simulator",
                        "-swift-version",
                        "5",
                        "-warnings-as-errors",
                        "-typecheck",
                        "-I",
                    ])
                    .arg(&dir);
                    if separate {
                        cmd.arg("-I")
                            .arg(dir.join("HostSDK/ExactBackgroundAdapter"));
                    }
                    let out = cmd
                        .arg("-import-objc-header")
                        .arg(&bridge)
                        .arg(root().join("apple/background/BackgroundHost.swift"))
                        .arg(&file)
                        .output()
                        .expect("invoke xcrun swiftc");
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    let _ = fs::remove_dir_all(&dir);
                    assert!(
                        out.status.success() && !stderr.contains("warning:"),
                        "emitted background hook (separate={separate}) failed iOS Simulator Swift typecheck:\n{stderr}"
                    );
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
    });
}

#[cfg(target_os = "macos")]
#[test]
fn background_host_decoder_and_host_idempotence_refuse_fail_open_seed() {
    let dir = std::env::temp_dir().join(format!("exact-bg-host-probe-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let host_src = fs::read_to_string(root().join("apple/background/BackgroundHost.swift"))
        .expect("read BackgroundHost.swift");
    let support = r#"
import Foundation
public enum ExactBackgroundHandlerOutcome: Equatable, Sendable { case done, retry }
public enum ExactBackgroundTaskKind: Equatable, Sendable { case refresh, processing }
public enum ExactBackgroundNetworkConstraint: Equatable, Sendable { case any, connected }
public struct ExactBackgroundConstraints: Equatable, Sendable {
  public init(network: ExactBackgroundNetworkConstraint = .connected, charging: Bool = false, requiresProcessing: Bool = false) {}
}
public struct ExactBackgroundTaskDeclaration: Equatable, Sendable {
  public let id: String
  public let handler: String
  public init(id: String, kind: ExactBackgroundTaskKind, handler: String, constraints: ExactBackgroundConstraints, slotIdentifier: String?) {
    self.id = id; self.handler = handler
  }
}
public final class ExactBackgroundFileRegistrationStore: Sendable {
  public init(file: URL) {}
  public static func canonicalApplicationSupport() -> ExactBackgroundFileRegistrationStore {
    ExactBackgroundFileRegistrationStore(file: FileManager.default.temporaryDirectory)
  }
}
public final class ExactBackgroundWakeContext: @unchecked Sendable {
  public var isAuthorized: Bool
  public init(isAuthorized: Bool) { self.isAuthorized = isAuthorized }
}
public protocol ExactBackgroundTaskHandler: Sendable {
  func run(context: ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome
}
public final class BGTask: @unchecked Sendable {}
public final class BGTaskScheduler: @unchecked Sendable {
  public static let shared = BGTaskScheduler()
  public var registered: [String] = []
  public func register(forTaskWithIdentifier id: String, using _: DispatchQueue?, launchHandler _: @escaping (BGTask) -> Void) -> Bool {
    registered.append(id); return true
  }
}
public final class ExactBackgroundCoordinator: @unchecked Sendable {
  let declarations: [ExactBackgroundTaskDeclaration]
  public init(store: ExactBackgroundFileRegistrationStore, scheduler: BGTaskScheduler, bundleId: String, declarations: [ExactBackgroundTaskDeclaration], strictDeclarations: Bool? = nil) {
    self.declarations = declarations
  }
  public func registerDeclaredSlots(using register: (String, @escaping @Sendable (BGTask) -> Void) -> Bool, reconcile _: Bool = true, handler _: @escaping @Sendable (String) -> (any ExactBackgroundTaskHandler)?) -> Bool {
    declarations.allSatisfy { register($0.id, { _ in }) }
  }
  public func reconcilePendingSlots(onlySlots _: Set<String>? = nil) {}
}
public final class AppDelegate: NSObject {}
"#;
    let probe = r#"
import Foundation
@main struct Probe {
  @MainActor static func main() {
    func check(_ cond: Bool, _ msg: String) { if !cond { fputs("FAIL: \(msg)\n", stderr); exit(1) } }
    check(exactDecodeBackgroundReply(Data([3])) == .done, "unit must be done")
    check(exactDecodeBackgroundReply(Data([1, 1])) == .done, "bool true must be done")
    check(exactDecodeBackgroundReply(Data([1, 0])) == .retry, "bool false must be retry")
    check(exactDecodeBackgroundReply(Data([2, 4, 0, 0, 0] + Array("done".utf8))) == .done, "string done must be done")
    check(exactDecodeBackgroundReply(Data([2, 5, 0, 0, 0] + Array("retry".utf8))) == .retry, "string retry must be retry")
    check(exactDecodeBackgroundReply(Data([2, 2, 0, 0, 0] + Array("ok".utf8))) == .retry, "unknown string must be retry")
    check(exactDecodeBackgroundReply(Data()) == .retry, "empty must be retry")
    check(exactDecodeBackgroundReply(Data([3, 0])) == .retry, "unit + trailing byte must be retry")
    check(exactDecodeBackgroundReply(Data([1, 1, 0])) == .retry, "bool + trailing byte must be retry")
    check(exactDecodeBackgroundReply(Data([1, 2])) == .retry, "non-boolean byte 2 must be retry")
    check(exactDecodeBackgroundReply(Data([1])) == .retry, "truncated bool must be retry")
    check(exactDecodeBackgroundReply(Data([2, 4, 0, 0, 0, 100])) == .retry, "truncated string must be retry")
    check(exactDecodeBackgroundReply(Data([2, 4, 0, 0, 0] + Array("done".utf8) + [0])) == .retry, "string + trailing byte must be retry")
    check(exactDecodeBackgroundReply(Data([0, 0, 0, 0, 0, 0, 0, 0, 0])) == .retry, "number must be retry")
    check(exactDecodeBackgroundReply(Data([4])) == .retry, "none must be retry")
    check(exactDecodeBackgroundReply(Data([5, 1, 0])) == .retry, "some(false) must be retry")
    check(exactDecodeBackgroundReply(Data([6, 1, 0, 0, 0, 1, 0])) == .retry, "list must be retry")
    check(exactDecodeBackgroundReply(Data([7, 0, 0, 0, 0])) == .retry, "record must be retry")
    check(exactDecodeBackgroundReply(Data([9])) == .retry, "unknown tag 9 must be retry")
    check(exactDecodeBackgroundReply(Data([255])) == .retry, "unknown tag 255 must be retry")

    let app = AppDelegate()
    let tasks = [(id: "vehicle", handler: "refreshVehicle", slotIdentifier: "com.example.refresh", processing: false, requiresNetwork: true, requiresExternalPower: false)]
    let host1 = exactStartBackgroundHost(app, tasks: tasks, invokeHandler: { name, _ in name == "refreshVehicle" ? .done : .retry })
    let host2 = exactStartBackgroundHost(app, tasks: tasks, invokeHandler: { _, _ in .retry })
    check(host1 === host2 && BGTaskScheduler.shared.registered == ["vehicle"], "host start was not idempotent")
    let h = host1.handler(for: "vehicle")!
    check(h.run(context: ExactBackgroundWakeContext(isAuthorized: false)) == .retry, "unauthorized context ran handler")
    check(h.run(context: ExactBackgroundWakeContext(isAuthorized: true)) == .done, "authorized context did not return done")
    print("HOST_PROBE_OK")
  }
}
"#;
    let run_variant = |tag: &str, body: &str| -> std::result::Result<(), String> {
        let adapted = body
            .replace("import BackgroundTasks\n", "")
            .replace("import ExactBackgroundAdapter\n", "")
            .replace("import ExactModules\n", "")
            .replace("import UIKit\n", "");
        let host_path = dir.join(format!("Host_{tag}.swift"));
        let support_path = dir.join(format!("Support_{tag}.swift"));
        let probe_path = dir.join(format!("Probe_{tag}.swift"));
        let bin = dir.join(format!("bin_{tag}"));
        fs::write(&host_path, adapted).unwrap();
        fs::write(&support_path, support).unwrap();
        fs::write(&probe_path, probe).unwrap();
        let comp = std::process::Command::new("swiftc")
            .args(["-swift-version", "5", "-warnings-as-errors", "-o"])
            .arg(&bin)
            .arg(&support_path)
            .arg(&host_path)
            .arg(&probe_path)
            .output()
            .unwrap();
        if !comp.status.success() {
            return Err(format!(
                "compile {tag} failed:\n{}",
                String::from_utf8_lossy(&comp.stderr)
            ));
        }
        let run = std::process::Command::new(&bin).output().unwrap();
        if run.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&run.stderr).to_string())
        }
    };
    let seeded = host_src.replacen(
        "default:\n    return .retry",
        "default:\n    return .done",
        1,
    );
    assert_ne!(seeded, host_src);
    let (baseline_res, seeded_res) = std::thread::scope(|scope| {
        let base = scope.spawn(|| run_variant("baseline", &host_src));
        let seed = scope.spawn(|| run_variant("seed_fail_open", &seeded));
        (base.join().unwrap(), seed.join().unwrap())
    });
    baseline_res.expect("BackgroundHost baseline probe must pass");
    let seeded_err = seeded_res.expect_err("fail-open decoder seed must be refused");
    assert!(seeded_err.contains("number must be retry"), "{seeded_err}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn background_tasks_select_on_per_app_standalone_products_and_refuse_shared_or_non_standalone() {
    use crate::build::core_product::{Own, Selected};
    use crate::build::BuildAction;

    let plain = contract::compile("component App:\n  view:\n    text \"Hi\"\n").unwrap();
    let manifest = serde_json::json!({
        "background_tasks": [{ "id": "vehicle", "kind": "refresh", "handler": "refreshVehicle" }]
    });
    for action in [
        BuildAction::Link,
        BuildAction::LinkOwn(Own::Core),
        BuildAction::LinkOwn(Own::Tier2),
    ] {
        let mut sel = Selected::of(&action);
        sel.select_app_providers(&plain, &manifest, true).unwrap();
        assert!(sel.background_tasks);
    }

    for (action, standalone) in [
        (BuildAction::LinkOwn(Own::Core), false),
        (BuildAction::LinkOwn(Own::DynamicCore), true),
        (BuildAction::LinkOwn(Own::Seed), true),
    ] {
        let mut sel = Selected::of(&action);
        let err = sel
            .select_app_providers(&plain, &manifest, standalone)
            .unwrap_err();
        assert!(err.contains("per-app standalone"), "{err}");
    }

    let mut plain_sel = Selected::of(&BuildAction::LinkOwn(Own::Core));
    plain_sel
        .select_app_providers(&plain, &serde_json::Value::Null, true)
        .unwrap();
    assert!(!plain_sel.background_tasks);
}

#[test]
fn invalid_duplicate_unsupported_or_unlinked_handlers_are_refused() {
    let plan = sample_plan();
    let valid_ibc = valid_sample_ibc();
    let make = |json: serde_json::Value| {
        let mut m = contract::Manifest::default();
        m.json = json;
        m
    };
    let check_err = |json: serde_json::Value, ibc: Option<&[u8]>, delivery: bool, needle: &str| {
        let err = prepare("com.example.dash", &make(json), &plan, ibc, delivery)
            .unwrap_err()
            .to_string();
        assert!(err.contains(needle), "expected {needle:?} in {err:?}");
    };

    check_err(
        serde_json::json!({ "background_tasks": [{ "id": "bad id", "kind": "refresh", "handler": "refreshVehicle" }] }),
        Some(&valid_ibc),
        false,
        "ASCII labels",
    );
    check_err(
        serde_json::json!({
            "background_tasks": [
                { "id": "vehicle", "kind": "refresh", "handler": "refreshVehicle" },
                { "id": "vehicle", "kind": "refresh", "handler": "refreshWeather" }
            ]
        }),
        Some(&valid_ibc),
        false,
        "duplicate background task id",
    );
    check_err(
        serde_json::json!({
            "background_tasks": [{
                "id": "vehicle",
                "kind": "refresh",
                "handler": "refreshVehicle",
                "constraints": { "ios": { "requiresExternalPower": true } }
            }]
        }),
        Some(&valid_ibc),
        false,
        "requiresExternalPower",
    );

    let valid = serde_json::json!({
        "background_tasks": [{ "id": "vehicle", "kind": "refresh", "handler": "refreshVehicle" }]
    });
    check_err(valid.clone(), None, false, "bundled app bytecode");
    check_err(valid.clone(), Some(&[]), false, "export verification");
    check_err(
        valid.clone(),
        Some(b"not-valid-ibc"),
        false,
        "export verification",
    );
    let missing_export_ibc = sample_ibc("export function otherFn() { return true; }");
    check_err(
        valid.clone(),
        Some(&missing_export_ibc),
        false,
        "export verification",
    );
    check_err(valid, Some(&valid_ibc), true, "over-the-air delivery");
    check_err(
        serde_json::json!({ "background_tasks": [{ "id": "v", "kind": "refresh", "handler": "notDeclared" }] }),
        Some(&valid_ibc),
        false,
        "not a declared Contract app source",
    );
    check_err(
        serde_json::json!({ "background_tasks": [{ "id": "v", "kind": "refresh", "handler": "withParam" }] }),
        Some(&valid_ibc),
        false,
        "parameter",
    );
    check_err(
        serde_json::json!({ "background_tasks": [{ "id": "v", "kind": "refresh", "handler": "returnsRecord" }] }),
        Some(&valid_ibc),
        false,
        "Record",
    );
}
