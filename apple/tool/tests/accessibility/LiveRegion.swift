import Foundation
import UIKit

typealias PlatformBox = UIView

enum SceneTable: UInt32 {
  case authored = 1
  case covered = 2
  case node = 3
  case text = 4
}
enum SceneKind: UInt32 {
  case box = 1
  case text = 2
  case progress = 3
  case button = 4
}
enum SceneFlag {
  static let disabled: UInt32 = 1 << 0
  static let layoutRtl: UInt32 = 1 << 1
  static let authoredInert: UInt32 = 1 << 2
  static let fieldKey: UInt32 = 1 << 3, focusable: UInt32 = 1 << 4
}
enum SceneState {
  static let selected: UInt32 = 1 << 7
  static let hidden: UInt32 = 1 << 0
  static let valued: UInt32 = 1 << 1
  static let vertical: UInt32 = 1 << 6
  static let livePolite: UInt32 = 1 << 2, liveAssertive: UInt32 = 1 << 3
  static let liveOff: UInt32 = 1 << 4, displayNone: UInt32 = 1 << 5
}
struct RoleAccess {
  var element: Bool = true
  var container: UIAccessibilityContainerType = .none
  var traits: UIAccessibilityTraits = []
  var modal: Bool = false
  var named: Bool = false
  var percent: Bool = false
}
enum SceneRole: UInt32 {
  case none = 0
  case text = 1
  case status = 2
  case button = 3
  case alert = 4
  case separator = 5
  case image = 6
  var control: Bool { self == .button }
  func traits(for kind: @autoclosure () -> UInt32?) -> UIAccessibilityTraits {
    self == .button ? .button : .staticText
  }
  var access: RoleAccess? { self == .separator ? RoleAccess(percent: true) : nil }
}
func stateTraits(_ state: UInt32) -> UIAccessibilityTraits {
  state & SceneState.selected != 0 ? .selected : []
}
func argument(_ name: String) -> String? { nil }

struct ExactSceneNode {
  var node: UInt32
  var generation: UInt32
  var kind: UInt32 = 2
  var flags: UInt32 = 0
}
struct ExactSceneAuthored {
  var node: UInt32
  var role: UInt32
  var state: UInt32 = 0
  var value: UInt32 = 0
}
struct ExactSceneText { var node: UInt32 }
struct ExactSceneRemoval {
  var key: UInt64
  var table: UInt32
}

final class Revision {
  var nodes: [ExactSceneNode] = []
  var roles: [ExactSceneAuthored] = []
  var texts: [ExactSceneText] = []
  var removals: [ExactSceneRemoval] = []
}

final class Snapshot {
  var nodes: [UInt32: ExactSceneNode] = [:]
  var roles: [UInt32: SceneRole] = [:]
  var authoredRows: [UInt32: ExactSceneAuthored] = [:]
  var texts: [UInt32: String] = [:]
  var parents: [UInt32: Int64] = [:]
  var childrenMap: [UInt32: [UInt32]] = [:]
  var all: [UInt32] = []
  var order: [UInt32] = []
  var hasModal = false
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func role(_ id: UInt32) -> SceneRole { roles[id] ?? .none }
  func text(_ id: UInt32) -> String { texts[id] ?? "" }
  func name(_ id: UInt32) -> String { role(id) == .alert ? "" : text(id) }
  func parent(_ id: UInt32) -> Int64 { parents[id] ?? -1 }
  func children(_ id: UInt32) -> [UInt32] { childrenMap[id] ?? [] }
  var blocked = false
  func inert(_ id: UInt32) -> Bool { blocked }
  func nativeTarget(_ id: UInt32) -> UInt32? { id }
  func subtree(_ roots: [UInt32]) -> [UInt32] {
    roots.flatMap { [$0] + subtree(children($0)) }
  }
  func place(_ id: UInt32) -> Int? { all.firstIndex(of: id) }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    if table == .authored { return authoredRows[id] as? T }
    return nil
  }
}

enum SceneNativeEvent { case key }
@MainActor
func coveredSearchRoots(_ host: SessionView) -> Set<UInt32>? { host.covered }

final class SessionView: UIView {
  var covered: Set<UInt32>?
  var keys: [String] = []
  func nativeInput(_ id: UInt32, _ event: SceneNativeEvent, value: String) {
    if id == 7 && event == .key { keys.append(value) }
  }
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var accessObjects: [UInt32: (UInt32, UIAccessibilityElement)] = [:]
  var presentedStates: [UInt32: UInt32] = [:]
  var liveRegionCadence: [UInt32: (TimeInterval, String)] = [:]
  var containerAccess = Set<ObjectIdentifier>()
  var openModal: UInt32?
  var announcements: [[String: Any]] = []
  var placements: [UInt32: CGRect] = [:]
  var postedStatuses: [String] = []
  var urgent: [Bool] = []

  func placement(_ id: UInt32) -> (UIView, CGRect)? {
    placements[id].map { (self, $0) }
  }
  func observeStatusProjection(_ observation: String) {}
  func observeStatusArgument(
    _ observation: String?, _ text: String, _ attributes: [NSAttributedString.Key: Any]
  ) -> NSAttributedString {
    postedStatuses.append(text)
    if #available(iOS 17, *) {
      urgent.append(
        attributes[.accessibilitySpeechAnnouncementPriority] as? UIAccessibilityPriority == .high)
    } else {
      urgent.append(attributes[.accessibilitySpeechQueueAnnouncement] as? Bool == false)
    }
    return NSAttributedString(string: text, attributes: attributes)
  }
}

@main
@MainActor
struct AccessObsMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  @available(iOS 17.0, *)
  static func checkSeparator() {
    let host = SessionView()
    let scene = host.snapshot!
    let flags = SceneFlag.focusable | SceneFlag.fieldKey
    let valued = SceneState.valued | SceneState.vertical
    scene.nodes[7] = ExactSceneNode(node: 7, generation: 3, flags: flags)
    check(separatorViewType(host, 7, UILabel.self) == UILabel.self, "replaced native label")
    check(separatorViewType(host, 7, PlatformBox.self) == PlatformBox.self, "replaced ordinary box")
    scene.roles[7] = .separator
    let view = separatorViewType(host, 7, PlatformBox.self).init()
    scene.texts[7] = "Resize sidebar"
    scene.authoredRows[7] = ExactSceneAuthored(
      node: 7, role: SceneRole.separator.rawValue, state: valued, value: 250_000)
    host.views[7] = view
    host.presentAccess(view, 7)
    let expected = NumberFormatter.localizedString(from: 0.25, number: .percent)
    check(view.accessibilityValue == expected, "missing normalized range")
    check(view.accessibilityTraits.contains(.adjustable), "no adjustment trait")
    let up = { view.accessibilityIncrement() }
    let down = { view.accessibilityDecrement() }
    up()
    down()
    scene.authoredRows[7]?.state = SceneState.valued
    up()
    down()
    let names = ["ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp"]
    check(host.keys == names.map { "\($0)\n\($0)\nfalse\nfalse" }, "wrong axis or key payload")
    host.keys.removeAll()
    scene.parents[7] = 8
    scene.nodes[8] = ExactSceneNode(node: 8, generation: 1)
    scene.authoredRows[8] = ExactSceneAuthored(
      node: 8, role: SceneRole.none.rawValue, state: SceneState.displayNone)
    up()
    scene.authoredRows[8] = nil
    host.covered = [8]
    down()
    host.covered = nil
    check(host.keys.isEmpty, "adjustment reached a hidden subtree")
    scene.nodes[7]?.flags = flags | SceneFlag.disabled
    up()
    scene.nodes[7]?.flags = SceneFlag.fieldKey
    down()
    scene.nodes[7]?.flags = SceneFlag.focusable
    up()
    scene.nodes[7]?.flags = flags
    scene.blocked = true
    up()
    scene.blocked = false
    view.accessibilityElementsHidden = true
    down()
    view.accessibilityElementsHidden = false
    scene.nodes[7]?.generation = 4
    up()
    down()
    host.presentAccess(view, 7)
    check(host.keys.isEmpty, "obsolete adjustment escaped")
    view.accessibilityIncrement()
    check(host.keys == ["ArrowDown\nArrowDown\nfalse\nfalse"], "rebound adjustment lost")
    scene.roles[7] = .text
    host.presentAccess(view, 7)
    check(
      !view.accessibilityTraits.contains(.adjustable) && view.accessibilityValue == nil,
      "adjustment survived a role change")
    scene.roles[7] = .separator
    scene.nodes[7]?.flags = 0
    scene.texts[7] = ""
    scene.authoredRows[7]?.state = 0
    host.presentAccess(view, 7)
    check(!view.isAccessibilityElement && host.accessibleTree(7).isEmpty, "blank divider")
    scene.texts[7] = "Resize"
    host.presentAccess(view, 7)
    check(
      view.isAccessibilityElement && !view.accessibilityTraits.contains(.adjustable),
      "passive separator became adjustable")
    scene.nodes[7]?.flags = flags
    scene.authoredRows[7]?.state = valued
    host.presentAccess(view, 7)
    host.resetRecycledAccess(7, view)
    host.keys.removeAll()
    up()
    down()
    check(host.keys.isEmpty, "recycled splitter delivered a key")
    check(
      view.accessibilityValue == nil
        && !view.accessibilityTraits.contains(.adjustable), "adjustment survived recycling")
  }

  static func checkButtonSelection() {
    let host = SessionView()
    let scene = host.snapshot!
    scene.nodes[7] = ExactSceneNode(node: 7, generation: 1, kind: SceneKind.button.rawValue)
    scene.roles[7] = .button
    let button = UIButton(type: .system)
    button.configuration = .plain()
    button.accessibilityIdentifier = "choice"
    var presses = 0
    button.addAction(UIAction { _ in presses += 1 }, for: .touchUpInside)
    for selected in [true, false, true] {
      scene.authoredRows[7] = ExactSceneAuthored(
        node: 7, role: SceneRole.button.rawValue, state: selected ? SceneState.selected : 0)
      host.presentAccess(button, 7)
      check(button.accessibilityTraits.contains(.selected) == selected, "wrong selected trait")
      check(button.isSelected == selected, "button and trait disagree")
      check(button.accessibilityIdentifier == "choice", "selection lost button identity")
    }
    check(presses == 0, "projection triggered an action")
    button.sendActions(for: .touchUpInside)
    button.sendActions(for: .touchUpInside)
    check(presses == 2 && button.isSelected, "repeated press changed committed selection")
    scene.nodes[7]?.flags = SceneFlag.disabled
    button.isEnabled = false
    host.presentAccess(button, 7)
    check(button.isSelected && button.accessibilityTraits.contains(.notEnabled), "disabled choice")
    scene.authoredRows[7] = nil
    host.presentAccess(button, 7)
    check(!button.isSelected && !button.accessibilityTraits.contains(.selected), "stale choice")

    // The platform owns the selection of a non-button control backed by UIButton.
    scene.nodes[7]?.kind = SceneKind.box.rawValue
    button.isSelected = true
    host.presentAccess(button, 7)
    check(button.isSelected, "overwrote native selection")
  }

  static func main() {
    checkButtonSelection()
    if #available(iOS 17.0, *) { checkSeparator() }
    // 1. Non-finite CGRect values MUST produce valid JSON without NSInvalidArgumentException.
    let nanRect = CGRect(x: CGFloat.nan, y: 12, width: CGFloat.infinity, height: 42)
    let encoded = rect(nanRect)
    check(
      encoded.allSatisfy(\.isFinite),
      "rect(nanRect) must produce only finite doubles; got \(encoded)")
    let infHeightRect = CGRect(x: 10, y: 20, width: 30, height: CGFloat.infinity)
    let infEncoded = rect(infHeightRect)
    check(
      infEncoded == [10.0, 20.0, 30.0, 0.0],
      "rect() must preserve finite components and sanitize Infinity; got \(infEncoded)")
    let nullEncoded = rect(.null)
    check(
      nullEncoded == [0.0, 0.0, 0.0, 0.0], "rect(.null) must sanitize to zeros; got \(nullEncoded)")
    let payload: [String: Any] = [
      "frame": encoded, "infFrame": infEncoded, "nullFrame": nullEncoded,
    ]
    check(JSONSerialization.isValidJSONObject(payload), "sanitized rect payload must be valid JSON")
    do {
      let bytes = try JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys])
      check(!bytes.isEmpty, "serialized JSON bytes must be non-empty")
    } catch {
      check(false, "JSONSerialization threw unexpectedly: \(error)")
    }

    // 2. accessObject() must sanitize non-finite placement frames so AX never gets NaN bounds.
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 320, height: 640))
    let s = host.snapshot!
    s.nodes[10] = ExactSceneNode(node: 10, generation: 1)
    s.roles[10] = .status
    s.texts[10] = "Token 1"
    s.all = [10]
    host.placements[10] = CGRect(x: CGFloat.nan, y: 10, width: 100, height: CGFloat.infinity)
    guard let axElem = host.accessObject(10) else {
      check(false, "accessObject(10) must return element")
      return
    }
    check(
      axElem.accessibilityFrameInContainerSpace == .zero,
      "accessObject must sanitize non-finite frame to .zero; got \(axElem.accessibilityFrameInContainerSpace)"
    )

    // 3. statusProjection must wire shouldAnnounceLiveText to debounce rapid mid-sentence tokens
    //    while announcing initial mount, sentence boundaries, and post-350ms settle.
    s.nodes[1] = ExactSceneNode(node: 1, generation: 1)
    s.roles[1] = .status
    s.texts[1] = ""
    s.all = [1]

    func applyToken(_ text: String, generation: UInt32 = 1) {
      let rev = Revision()
      rev.nodes = [ExactSceneNode(node: 1, generation: generation)]
      rev.texts = [ExactSceneText(node: 1)]
      let post = host.statusProjection(s, rev, moved: [], entries: [], inert: [])
      s.nodes[1] = ExactSceneNode(node: 1, generation: generation)
      s.texts[1] = text
      post([])
    }

    // Initial non-empty token announces immediately (first appearance).
    applyToken("Hel")
    check(
      host.postedStatuses == ["Hel"],
      "first status appearance must announce; got \(host.postedStatuses)")

    // Rapid streaming tokens (< 350ms, no sentence boundary) MUST be debounced!
    applyToken("Hello")
    applyToken("Hello wor")
    applyToken("Hello world")
    check(
      host.postedStatuses == ["Hel"],
      "rapid mid-sentence tokens must be debounced by shouldAnnounceLiveText; got \(host.postedStatuses)"
    )

    // Sentence boundary ('.', '!', '?', '\n') announces immediately even within 350ms!
    applyToken("Hello world.")
    check(
      host.postedStatuses == ["Hel", "Hello world."],
      "sentence boundary must flush announcement immediately; got \(host.postedStatuses)"
    )

    // Generation bump / re-mount with same text re-announces (not stuck in stale debounce state).
    applyToken("Hello world.", generation: 2)
    check(
      host.postedStatuses == ["Hel", "Hello world.", "Hello world."],
      "remounted status with new generation must re-announce; got \(host.postedStatuses)"
    )

    check(host.urgent == [false, false, false], "status must queue")
    s.roles[1] = .alert
    s.authoredRows[1] = ExactSceneAuthored(node: 1, role: SceneRole.alert.rawValue)
    applyToken("Offline", generation: 3)
    applyToken("Offline", generation: 3)
    applyToken("Retry later", generation: 3)
    check(
      host.postedStatuses.suffix(2) == ["Offline", "Retry later"]
        && host.urgent.suffix(2) == [true, true],
      "an alert must interrupt once per change")
    s.authoredRows[1]?.state = SceneState.liveOff
    applyToken("Quiet", generation: 4)
    check(host.postedStatuses.count == 5, "aria-live=off announced")
    let label = UILabel()
    label.text = s.text(1)
    host.presentAccess(label, 1)
    check(label.accessibilityLabel == "Quiet", "turning off announcements hid the alert label")
    s.authoredRows[1]?.state = SceneState.livePolite
    applyToken("Queued", generation: 5)
    check(
      host.postedStatuses.last == "Queued" && host.urgent.last == false, "polite alert interrupted")
    s.authoredRows[1]?.state = SceneState.liveAssertive
    s.roles[1] = .status
    applyToken("Important", generation: 6)
    check(
      host.postedStatuses.last == "Important" && host.urgent.last == true, "assertive status queued"
    )

    // Updating the body alone must include its heading but omit the button and hidden text.
    s.roles[1] = .alert
    s.authoredRows[1]?.state = 0
    s.texts[1] = ""
    s.childrenMap[1] = [2, 3, 4, 5]
    for id: UInt32 in [2, 3, 4, 5] {
      s.nodes[id] = ExactSceneNode(node: id, generation: 1)
      s.parents[id] = 1
      s.roles[id] = id == 4 ? .button : .text
    }
    s.authoredRows[5] = ExactSceneAuthored(
      node: 5, role: SceneRole.text.rawValue, state: SceneState.hidden)
    s.texts = [2: "Load failed", 3: "Old", 4: "Retry", 5: "Hidden"]
    let edit = Revision()
    edit.texts = [ExactSceneText(node: 3)]
    let postEdit = host.statusProjection(s, edit, moved: [], entries: [], inert: [])
    s.texts[3] = "Try again"
    postEdit([])
    check(
      host.postedStatuses.last == "Load failed Try again", "alert lost or duplicated its message")

    for id: UInt32 in [1, 2, 3, 4, 5] {
      host.placements[id] = host.bounds
    }
    let labels = host.accessibleTree(1).compactMap { ($0 as? NSObject)?.accessibilityLabel }
    check(
      labels.filter { !$0.isEmpty } == ["Load failed", "Try again", "Retry"],
      "alert children must remain accessible in reading order")
    // A hidden result group can keep its nodes while the search field stays focused.
    s.nodes[6] = ExactSceneNode(node: 6, generation: 1)
    s.parents[1] = 6
    s.childrenMap[6] = [1]
    s.authoredRows[6] = ExactSceneAuthored(
      node: 6, role: SceneRole.none.rawValue, state: SceneState.displayNone)
    check(
      host.accessibleTree(6).isEmpty && host.accessibleTree(6, forAutomation: true).isEmpty,
      "display:none results remained in the accessibility tree")
    check(
      host.accessibleTree(1).isEmpty && host.accessibleTree(1, forAutomation: true).isEmpty,
      "a direct accessibility request bypassed a hidden ancestor")
    let count = host.postedStatuses.count
    let hiddenEdit = host.statusProjection(s, edit, moved: [], entries: [], inert: [])
    s.texts[3] = "Hidden edit"
    hiddenEdit([])
    check(host.postedStatuses.count == count, "a hidden descendant interrupted")
    let reveal = Revision()
    reveal.removals = [ExactSceneRemoval(key: 6, table: SceneTable.authored.rawValue)]
    let postReveal = host.statusProjection(s, reveal, moved: [], entries: [], inert: [])
    s.authoredRows[6] = nil
    postReveal([])
    check(
      host.postedStatuses.count == count + 1
        && host.postedStatuses.last == "Load failed Hidden edit",
      "revealing a retained alert must announce its current text once")
    s.texts[3] = "Try again"
    check(
      host.accessibleTree(6, forAutomation: true).compactMap {
        ($0 as? NSObject)?.accessibilityLabel
      } == labels,
      "revealed results did not return to automation")
    check(
      !host.accessibleTree(1).isEmpty && !host.accessibleTree(1, forAutomation: true).isEmpty,
      "a direct accessibility request stayed hidden after reveal")
    host.covered = [6]
    let coveredEdit = host.statusProjection(s, edit, moved: [], entries: [], inert: [])
    s.texts[3] = "Behind a detail"
    coveredEdit([])
    check(
      host.postedStatuses.count == count + 1 && host.accessibleTree(1).isEmpty,
      "covered results interrupted")
    host.covered = nil
    let visibleEdit = host.statusProjection(s, edit, moved: [], entries: [], inert: [])
    s.texts[3] = "Visible edit"
    visibleEdit([])
    check(host.postedStatuses.last == "Load failed Visible edit", "visible result stayed silent")
    let remove = Revision()
    remove.removals = [ExactSceneRemoval(key: 3, table: SceneTable.node.rawValue)]
    let postRemoval = host.statusProjection(s, remove, moved: [], entries: [], inert: [])
    s.childrenMap[1] = [2, 4, 5]
    s.nodes[3] = nil
    s.parents[3] = nil
    postRemoval([])
    check(host.postedStatuses.last == "Load failed", "removed child left the old message")
    s.authoredRows[1]?.state = SceneState.hidden
    applyToken("Invisible", generation: 7)
    check(host.postedStatuses.last == "Load failed", "hidden alert interrupted")

    print("OBSERVATION_AND_LIVE_REGION_PASSED")
    exit(0)
  }
}
