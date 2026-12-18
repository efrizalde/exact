import Foundation
import UIKit

// The snapshot and session surface `TabBarHost.swift` reads, for harnesses that compile it alone.

enum SceneTable: UInt32 {
  case tabbar = 1
  case tabbaritem = 2
  case colourscope = 3
}

enum SceneScopeScheme: UInt32 {
  case inherit = 0
  case light = 1
  case dark = 2
}

enum SceneScopeAccent: UInt32 {
  case inherit = 0
  case auto = 1
  case rgba = 2
}

struct ExactSceneTabBar {
  var node: UInt32
  var outlet: UInt32
  var selected_index: UInt32
  var hidden: UInt32
  var accessory: UInt32
  var item_count: UInt32 = 2
  var minimize: UInt32 = 0
}

struct ExactSceneEntry {
  var visit: UInt64 = 1
  var node: UInt32 = 1
  var outlet: UInt32 = 10
  var presented_stack: UInt32 = 1
  var column: UInt32 = 0
}

struct ExactSceneTabBarItem {
  var node: UInt32
  var bar: UInt32
  var ordinal: UInt32
  var flags: UInt32
}

struct ExactSceneColourScope {
  var node: UInt32
  var scheme: UInt32
  var accent: UInt32
  var light: UInt32
  var dark: UInt32
}

struct ExactSceneNode {
  var node: UInt32
  var generation: UInt32
}

final class FakeSideTextStore {
  var texts: [UInt64: String] = [:]
}

func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var count = 0
  guard let ptr = read(&count), count > 0 else { return "" }
  return String(decoding: UnsafeBufferPointer(start: ptr, count: count), as: UTF8.self)
}

func exact_snapshot_side_text(
  _ raw: UnsafeMutableRawPointer?,
  _ table: UInt32,
  _ key: UInt64,
  _ len: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? {
  guard let raw else {
    len.pointee = 0
    return nil
  }
  let store = Unmanaged<FakeSideTextStore>.fromOpaque(raw).takeUnretainedValue()
  let s = store.texts[key] ?? ""
  let bytes = Array(s.utf8)
  len.pointee = bytes.count
  let buf = UnsafeMutablePointer<UInt8>.allocate(capacity: max(1, bytes.count))
  if !bytes.isEmpty { buf.initialize(from: bytes, count: bytes.count) }
  return UnsafePointer(buf)
}

final class Snapshot {
  let sideTexts = FakeSideTextStore()
  var raw: UnsafeMutableRawPointer? { Unmanaged.passUnretained(sideTexts).toOpaque() }
  var all: [UInt32] = []
  var parents: [UInt32: Int64] = [:]
  var kids: [UInt32: [UInt32]] = [:]
  var tabBarRow: ExactSceneTabBar?
  var itemRows: [UInt32: ExactSceneTabBarItem] = [:]
  var scopeRows: [UInt32: ExactSceneColourScope] = [:]
  var inertNodes: Set<UInt32> = []
  var barCovered: Set<UInt32> = []

  func parent(_ id: UInt32) -> Int64 { parents[id] ?? -1 }
  func children(_ id: UInt32) -> [UInt32] { kids[id] ?? [] }
  func inert(_ id: UInt32) -> Bool { inertNodes.contains(id) || barCovered.contains(id) }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool { !inertNodes.contains(id) }
  func node(_ id: UInt32) -> ExactSceneNode? { ExactSceneNode(node: id, generation: 1) }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .tabbar:
      guard let row = tabBarRow, row.node == id else { return nil }
      return row as? T
    case .tabbaritem:
      return itemRows[id] as? T
    case .colourscope:
      return scopeRows[id] as? T
    }
  }
}

final class SessionView: UIView {
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var navigation: [UInt32: UINavigationController] = [:]
  var controllers: [UInt64: UIViewController] = [:]
  var acknowledgement: AnyObject?
  var owner: UIViewController?
  var pressedNodes: [UInt32] = []
  var switchedCount: Int = 0
  func hostViewController() -> UIViewController? { owner }
  func mount(_ id: UInt32, ordering: Bool, framing: Bool) {}
  func frameView(_ v: UIView, _ r: CGRect) { v.frame = r }
  func dispatchPress(_ node: UInt32, generation: UInt32, snapshot: Snapshot) {
    pressedNodes.append(node)
  }
  func makePrimaryNavigationController(outlet: UInt32) -> UINavigationController {
    let nav = UINavigationController()
    nav.delegate = navDelegate
    return nav
  }
  func switchPrimaryNavigation(outlet: UInt32, to nav: UINavigationController) {
    if navigation[outlet] !== nav { switchedCount += 1 }
    navigation[outlet] = nav
  }
  var navDelegate: UINavigationControllerDelegate?
  func symbolImage(_ key: String, points: CGFloat = 17) -> UIImage? { nil }
  func placement(_ id: UInt32) -> (UIView, CGRect)? { nil }
  var splitCounts: [UInt32: Int] = [:]
  var secondaryNavs: [(outlet: UInt32, column: UInt32, nav: UINavigationController)] = []
  func splitColumnCount(_ outlet: UInt32) -> Int { splitCounts[outlet] ?? 0 }
  func layoutSplitColumns(_ outlet: UInt32) {}
  func splitColumnNavs() -> [UINavigationController] { secondaryNavs.map(\.nav) }
  func splitColumnOwner(_ nav: UINavigationController) -> (outlet: UInt32, column: UInt32)? {
    secondaryNavs.first { $0.nav === nav }.map { ($0.outlet, $0.column) }
  }
  func entryGroups() -> [UInt32: [ExactSceneEntry]] { [:] }
  func layoutEntries() {}
  func packedControlColour(_ light: UInt32, _ dark: UInt32) -> UIColor {
    UIColor { traits in
      let n = traits.userInterfaceStyle == .dark ? dark : light
      return UIColor(
        red: CGFloat(n >> 24 & 255) / 255, green: CGFloat(n >> 16 & 255) / 255,
        blue: CGFloat(n >> 8 & 255) / 255, alpha: CGFloat(n & 255) / 255)
    }
  }
}
