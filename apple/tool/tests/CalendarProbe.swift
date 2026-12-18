import UIKit

enum Table { case formcontrol }
struct ExactSceneFormControl {
  var flags: UInt32
  var min: Float
  var max: Float
}
struct NativeTarget {
  struct Target {
    let node: UInt32
    let generation: UInt32
  }
  let target: Target
}
final class Snapshot {
  var generation: UInt32 = 1
  var day = ""
  var blocked = false
  var limits: ExactSceneFormControl?
  func row(_ id: UInt32, _ table: Table) -> ExactSceneFormControl? { limits }
  func inert(_ id: UInt32) -> Bool { blocked }
  func text(_ id: UInt32) -> String { day }
  func name(_ id: UInt32) -> String { "Sample date" }
  func nativeTarget(_ id: UInt32) -> NativeTarget? {
    NativeTarget(target: .init(node: id, generation: generation))
  }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool { generation == self.generation }
}
enum SceneNativeEvent { case controlinput, controlchange }
final class SessionView {
  var snapshot: Snapshot?
  var views = [UInt32: UIView]()
  var events = [String]()
  func postNativeInput(_ target: NativeTarget, _ kind: SceneNativeEvent, value: String) -> Bool {
    events.append("\(kind) \(value)")
    return true
  }
  func runPosted(shown: Bool) { precondition(shown && events.count == 2) }
}

@MainActor final class Delegate: UIResponder, UIApplicationDelegate {
  var window: UIWindow?
  let owner = UIViewController()
  let host = SessionView()
  let scene = Snapshot()
  let picker = SceneDatePicker()
  func application(
    _ app: UIApplication,
    didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    UIView.setAnimationsEnabled(false)
    let win = UIWindow(frame: UIScreen.main.bounds)
    window = win
    win.rootViewController = owner
    owner.view.backgroundColor = .white
    win.makeKeyAndVisible()
    host.snapshot = scene
    picker.tag = 7
    host.views[7] = picker
    owner.view.addSubview(picker)
    picker.frame = CGRect(x: 24, y: 90, width: 192, height: 44)
    Task { await run() }
    return true
  }
  func wait(_ condition: () -> Bool) async {
    let deadline = Date().addingTimeInterval(10)
    while !condition() && Date() < deadline { try? await Task.sleep(nanoseconds: 50_000_000) }
    precondition(condition())
  }
  func open() async -> UICalendarSelectionSingleDate {
    await wait { self.owner.presentedViewController == nil }
    picker.sendActions(for: .primaryActionTriggered)
    await wait {
      self.owner.presentedViewController?.view.window != nil
        && self.owner.presentedViewController?.isBeingPresented == false
    }
    let top = owner.presentedViewController as! UINavigationController
    let calendar = top.topViewController!.view as! UICalendarView
    precondition(calendar.calendar.identifier == .gregorian && calendar.timeZone == .current)
    return calendar.selectionBehavior as! UICalendarSelectionSingleDate
  }
  func cancel() async {
    let panel = owner.presentedViewController as! UINavigationController
    let item = panel.topViewController!.navigationItem.rightBarButtonItem!
    UIApplication.shared.sendAction(item.action!, to: item.target, from: item, for: nil)
    await wait { self.owner.presentedViewController == nil }
  }
  func update(_ day: String) {
    scene.day = day
    picker.apply(host, 7)
  }
  func run() async {
    await wait { self.picker.window != nil }
    let cal = Calendar(identifier: .gregorian)
    let now = Date()
    let today = cal.dateComponents([.year, .month, .day], from: now)
    let label = PickerValue.display(now, isTime: false)!
    update("")
    precondition(picker.configuration?.title == nil && picker.accessibilityValue == nil)
    let first = await open()
    precondition(picker.accessibilityLabel == "Sample date" && picker.configuration?.image != nil)
    if first.selectedDate != nil {
      print("Unexpected selected day")
      fflush(stdout)
      exit(0)
    }
    await cancel()
    picker.dateSelection(first, didSelectDate: today)
    precondition(host.events.isEmpty)
    update("2024-02-29")
    precondition(picker.configuration?.image == nil && picker.configuration?.title != nil)
    precondition(picker.accessibilityValue == picker.configuration?.title)
    let prior = await open()
    precondition(prior.selectedDate?.day == 29)
    update("")
    await wait { self.owner.presentedViewController == nil }
    let detached = await open()
    precondition(detached.selectedDate == nil && picker.configuration?.title == nil)
    precondition(picker.accessibilityValue == nil && picker.configuration?.image != nil)
    picker.removeFromSuperview()
    await wait { self.owner.presentedViewController == nil }
    owner.view.addSubview(picker)
    picker.dateSelection(detached, didSelectDate: today)
    let second = await open()
    precondition(second.selectedDate == nil)
    picker.dateSelection(prior, didSelectDate: today)
    precondition(host.events.isEmpty)
    picker.dateSelection(second, didSelectDate: today)
    picker.dateSelection(second, didSelectDate: today)
    precondition(host.events == ["controlinput " + label, "controlchange " + label])
    host.events.removeAll()
    let stale = await open()
    scene.generation += 1
    picker.dateSelection(stale, didSelectDate: today)
    precondition(host.events.isEmpty)
    let blocked = await open()
    scene.blocked = true
    picker.dateSelection(blocked, didSelectDate: today)
    scene.blocked = false
    let disabled = await open()
    picker.isEnabled = false
    picker.dateSelection(disabled, didSelectDate: today)
    picker.isEnabled = true
    let replaced = await open()
    host.views.removeAll()
    picker.dateSelection(replaced, didSelectDate: today)
    host.views[7] = picker
    precondition(host.events.isEmpty)
    let earlier = await open()
    scene.limits = .init(flags: 24, min: 19723, max: 19723)
    update("")
    await wait { self.owner.presentedViewController == nil }
    picker.dateSelection(earlier, didSelectDate: DateComponents(year: 2024, month: 1, day: 1))
    let limited = await open()
    precondition(limited.selectedDate == nil)
    picker.dateSelection(limited, didSelectDate: DateComponents(year: 2024, month: 1, day: 2))
    precondition(host.events.isEmpty)
    let exact = await open()
    picker.dateSelection(exact, didSelectDate: DateComponents(year: 2024, month: 1, day: 1))
    precondition(host.events == ["controlinput 2024-01-01", "controlchange 2024-01-01"])
    host.events.removeAll()
    await wait { self.owner.presentedViewController == nil }
    scene.limits = .init(flags: 24, min: -141437, max: -141428)
    update("1582-10-10")
    picker.sendActions(for: .primaryActionTriggered)
    precondition(owner.presentedViewController == nil && host.events.isEmpty)
    scene.limits = nil
    update("1582-10-10")
    let cutover = await open()
    precondition(cutover.selectedDate == nil)
    picker.dateSelection(cutover, didSelectDate: DateComponents(year: 1582, month: 10, day: 15))
    precondition(host.events == ["controlinput 1582-10-15", "controlchange 1582-10-15"])
    scene.limits = .init(flags: 8, min: 1_100_000, max: 0)
    update("9999-12-31")
    let far = await open()
    precondition(far.selectedDate?.year == 9999)
    await cancel()
    print("Calendar checks passed")
    fflush(stdout)
    exit(0)
  }
}
UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(Delegate.self))
