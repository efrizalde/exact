//! LLP 1172.008.001 D2: the UIKit host combines its windows' wake results into the
//! application's idle-timer switch with no redundant write and no write from a stale
//! delivery. `WakeCombiner.swift` holds that rule apart from UIKit, so a macOS `swiftc`
//! runs it against the delivery orders a device produces.
#![cfg(target_os = "macos")]

mod screen;
use screen::compile_and_run;

const COMBINER: &str = include_str!("../wakelock/WakeCombiner.swift");
const COORDINATOR: &str = include_str!("../wakelock/Wakelock.swift");

/// The UIKit names the coordinator reads, as plain types a macOS `swiftc` compiles.
const UIKIT: &str = r#"
import Foundation

@MainActor final class UIApplication: NSObject {
  static let shared = UIApplication()
  var value = false
  var writes = 0
  var isIdleTimerDisabled: Bool {
    get { value }
    set { writes += 1; value = newValue }
  }
}
final class UIScene {
  static let willEnterForegroundNotification = Notification.Name("willEnterForeground")
  static let didActivateNotification = Notification.Name("didActivate")
  static let didEnterBackgroundNotification = Notification.Name("didEnterBackground")
  static let didDisconnectNotification = Notification.Name("didDisconnect")
  enum State { case foregroundActive, foregroundInactive, background, unattached }
  var activationState: State = .foregroundActive
}
final class Window { var windowScene: UIScene? = UIScene() }
final class Modals { var presentedWindow: Window? }
struct Snapshot {
  struct Header { var session: UInt64 = 3 }
  var header = Header()
}
struct ExactWakeRecord {
  var incarnation: UInt64 = 0
  var revision: UInt64 = 0
  var held = false
}
final class SessionView {
  var modals = Modals()
  var window: Window?
  var snapshot: Snapshot? = Snapshot()
  var session: Int? = 1
}
func readWakelock(_ session: Int, _ record: inout ExactWakeRecord) -> Bool {
  record = ExactWakeRecord(incarnation: 1, revision: 1, held: true)
  return true
}

@main struct Check {
  @MainActor static func main() {
    var failures = 0
    func check(_ ok: Bool, _ what: String) {
      if !ok { failures += 1; print(what) }
    }
    let app = UIApplication.shared
    let view = SessionView()
    let window = Window()
    view.window = window
    updateWakelockWindow(view)
    check(app.value && app.writes == 1, "attaching reads the committed result and holds")
    // A full-screen modal the view presents detaches the view; the modal stays shown.
    view.modals.presentedWindow = window
    view.window = nil
    updateWakelockWindow(view)
    check(app.value && app.writes == 1, "a presenter shown through its modal keeps holding")
    view.modals.presentedWindow = nil
    updateWakelockWindow(view)
    check(!app.value && app.writes == 2, "detaching releases")
    view.window = window
    updateWakelockWindow(view)
    check(app.value && app.writes == 3, "reattaching holds again")
    closeWakelock(view)
    check(!app.value && app.writes == 4, "teardown releases")
    exit(failures == 0 ? 0 : 1)
  }
}
"#;

/// The coordinator's source with UIKit replaced by the plain types above.
fn coordinator(source: &str) -> String {
    let opened = "#if canImport(UIKit)\n  import UIKit\n";
    assert_eq!(source.matches(opened).count(), 1);
    let body = source.replacen(opened, "import Foundation\n", 1);
    let body = body
        .trim_end()
        .strip_suffix("#endif")
        .expect("the UIKit guard closes last");
    body.to_owned()
}

const HARNESS: &str = r#"
import Foundation

final class Window {}
var failures = 0
func check(_ ok: Bool, _ what: String, line: UInt = #line) {
  if !ok {
    failures += 1
    print("line \(line): \(what)")
  }
}

/// The switch and the writes the combiner asked for.
var switchValue = false
var combiner = WakeCombiner()
func apply() {
  if let value = combiner.apply(current: switchValue) {
    switchValue = value
    combiner.confirm(switchValue)
  }
}
func delivery(_ session: UInt64, _ incarnation: UInt64, _ revision: UInt64, _ held: Bool)
  -> WakeCombiner.Delivery
{
  WakeCombiner.Delivery(session: session, incarnation: incarnation, revision: revision, held: held)
}

let a = Window()
let b = Window()
let ia = ObjectIdentifier(a)
let ib = ObjectIdentifier(b)

// One foreground window holds; a repeated delivery is dropped and writes nothing.
combiner.setForeground(ia, true)
check(combiner.deliver(ia, delivery(1, 1, 1, true)), "first delivery kept")
apply()
check(switchValue && combiner.writes == 1, "holding writes once")
check(!combiner.deliver(ia, delivery(1, 1, 1, true)), "a repeated delivery is dropped")
apply()
check(combiner.writes == 1, "no redundant write")

// Skipped and stale revisions: revision 3 after 1 is kept; 2 afterwards is stale.
check(combiner.deliver(ia, delivery(1, 1, 3, true)), "a later revision skips the ones between")
check(!combiner.deliver(ia, delivery(1, 1, 2, false)), "a stale revision is dropped")
apply()
check(switchValue && combiner.writes == 1, "no write from a stale revision")

// A second window holds too; the first releasing leaves the switch alone.
combiner.setForeground(ib, true)
combiner.deliver(ib, delivery(2, 1, 1, true))
apply()
combiner.deliver(ia, delivery(1, 1, 4, false))
apply()
check(switchValue && combiner.writes == 1, "the second window still holds")

// Background releases the contribution; resume reads it again.
combiner.setForeground(ib, false)
apply()
check(!switchValue && combiner.writes == 2, "background restores the prior setting")
combiner.setForeground(ib, true)
check(!combiner.deliver(ib, delivery(2, 1, 1, true)), "the resampled result is the kept one")
apply()
check(switchValue && combiner.writes == 3, "resume holds again")

// A window's new session replaces the old one whatever its stamp.
check(combiner.deliver(ib, delivery(9, 1, 1, false)), "a later session is kept")
apply()
check(!switchValue && combiner.writes == 4, "the new session releases")
check(combiner.deliver(ia, delivery(1, 2, 1, true)), "a later incarnation is kept")
apply()
check(switchValue && combiner.writes == 5, "a reopened session holds")

// Teardown releases; the switch returns to the setting found before holding.
combiner.detach(ia)
combiner.detach(ib)
apply()
check(!switchValue && combiner.writes == 6, "teardown restores")
apply()
check(combiner.writes == 6, "nothing more to write")

// Another user of the switch already disabled the idle timer: holding and releasing
// writes nothing and leaves their setting.
var shared = WakeCombiner()
var other = true
shared.setForeground(ia, true)
shared.deliver(ia, delivery(1, 1, 1, true))
if let value = shared.apply(current: other) { other = value }
shared.deliver(ia, delivery(1, 1, 2, false))
if let value = shared.apply(current: other) { other = value }
check(other && shared.writes == 0, "a prior setting is preserved")

// A background window's result is kept but contributes nothing.
var quiet = WakeCombiner()
var off = false
quiet.deliver(ia, delivery(1, 1, 1, true))
if let value = quiet.apply(current: off) { off = value }
check(!off && quiet.writes == 0, "a background window holds nothing")

// A view attached to a window after its session's result changed holds at once, with no
// new delivery; detached, it releases and keeps the delivery for its return.
var attach = WakeCombiner()
var shown = false
func step(_ c: inout WakeCombiner) {
  if let value = c.apply(current: shown) {
    shown = value
    c.confirm(shown)
  }
}
attach.deliver(ia, delivery(1, 1, 3, true))
step(&attach)
check(!shown && attach.writes == 0, "an unattached view holds nothing")
attach.setForeground(ia, true)
step(&attach)
check(shown && attach.writes == 1, "attaching samples the committed result")
attach.setForeground(ia, false)
step(&attach)
check(!shown && attach.writes == 2, "detaching releases")
attach.setForeground(ia, true)
step(&attach)
check(shown && attach.writes == 3, "reattaching holds again without a delivery")

// A switch that refuses: the refusal is kept apart from what the window wants, and a
// repeated delivery writes nothing more.
var refusing = WakeCombiner()
var stuck = false
func tryWrite(_ c: inout WakeCombiner) {
  if c.apply(current: stuck) != nil { c.confirm(stuck) }
}
refusing.setForeground(ia, true)
refusing.deliver(ia, delivery(1, 1, 1, true))
tryWrite(&refusing)
check(refusing.desired && refusing.refused && refusing.writes == 1, "a refusal is observed")
for revision in 2...4 {
  refusing.deliver(ia, delivery(1, 1, UInt64(revision), true))
  tryWrite(&refusing)
}
check(refusing.writes == 1, "a refused value is not written again")
refusing.deliver(ia, delivery(1, 1, 5, false))
tryWrite(&refusing)
check(!refusing.desired && !refusing.refused && refusing.writes == 1, "release clears it")

exit(failures == 0 ? 0 : 1)
"#;

fn run(combiner: &str, tag: &str) -> std::process::Output {
    compile_and_run(
        tag,
        &[("WakeCombiner.swift", combiner), ("main.swift", HARNESS)],
        &[],
    )
}

fn seeded(from: &str, to: &str) -> String {
    assert_eq!(COMBINER.matches(from).count(), 1, "{from}");
    COMBINER.replace(from, to)
}

#[test]
fn windows_combine_into_one_switch_without_stale_or_redundant_writes() {
    let pass = run(COMBINER, "clean");
    assert!(
        pass.status.success(),
        "{}",
        String::from_utf8_lossy(&pass.stdout)
    );
    // Each seeded fault must be refused: a repeated revision kept, a write when the switch
    // already agrees, a background window contributing, a release that leaves the switch
    // as it was held, a refused value written again, and a detached view still holding.
    for (tag, from, to) in [
        (
            "repeated",
            "delivery.revision > kept.revision",
            "delivery.revision >= kept.revision",
        ),
        (
            "redundant",
            "guard !current else { return settled() }",
            "guard true else { return settled() }",
        ),
        (
            "background",
            "foreground.contains { latest[$0]?.held == true }",
            "latest.values.contains { $0.held }",
        ),
        ("unrestored", "guard current != restore", "guard false"),
        (
            "rewritten",
            "if refused, attempted == target {",
            "if false, attempted == target {",
        ),
        (
            "detached",
            "      foreground.remove(window)\n    }\n  }",
            "    }\n  }",
        ),
    ] {
        let failed = run(&seeded(from, to), tag);
        assert!(!failed.status.success(), "the {tag} fault passed");
    }
}

/// LLP 1172.008.001 D1, D2: attaching a view reads the committed result at once, a view
/// shown through a full-screen modal it presents keeps holding, and detaching or teardown
/// releases, each with one write.
#[test]
fn the_coordinator_follows_attachment_and_a_presented_modal() {
    let check = |source: &str, tag| {
        compile_and_run(
            tag,
            &[
                ("WakeCombiner.swift", COMBINER),
                ("Wakelock.swift", &coordinator(source)),
                ("Check.swift", UIKIT),
            ],
            &["-parse-as-library", "-D", "NAVIGATION"],
        )
    };
    let pass = check(COORDINATOR, "coordinator");
    assert!(
        pass.status.success(),
        "{}",
        String::from_utf8_lossy(&pass.stdout)
    );
    let seed = |from: &str, to: &str| {
        assert_eq!(COORDINATOR.matches(from).count(), 1, "{from}");
        COORDINATOR.replace(from, to)
    };
    for (tag, source) in [
        (
            "modal",
            seed(
                "window = window ?? view.modals.presentedWindow",
                "_ = window",
            ),
        ),
        (
            "attach",
            seed(
                "WakeCoordinator.attached(create: view.window != nil)?.sync(view)",
                "_ = view",
            ),
        ),
    ] {
        assert!(
            !check(&source, tag).status.success(),
            "the {tag} fault passed"
        );
    }
}
