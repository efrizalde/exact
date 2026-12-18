import UIKit

@MainActor @inline(__always) func chromeReadoutsEnabled(_: SessionView) -> Bool { true }
@MainActor @inline(__always) func chromeReadoutCacheEnabled(_: ChromeBarCache) -> Bool { true }
@MainActor func chromeOwnsReadoutView(_ s: SessionView, _ id: UInt32, _ view: UIView) -> Bool {
  ChromeBarCache.attached(to: s)?.itemsByNode[id]?.customView === view
}
@MainActor func chromeReadoutRoute(_: SessionView, _ id: UInt32, _ scene: Snapshot) -> UInt32? {
  guard let item: ExactSceneChromeItem = scene.row(id, .chromeitem),
    (item.flags & chromeReadoutFlag) != 0,
    let chrome: ExactSceneChrome = scene.row(item.route, .chrome),
    chrome.bar != 2, chrome.header == item.header
  else { return nil }
  return item.route
}
@MainActor func chromeReadoutInert(_ s: SessionView, _ id: UInt32, _ scene: Snapshot) -> Bool? {
  guard chromeReadoutRoute(s, id, scene) != nil,
    let item: ExactSceneChromeItem = scene.row(id, .chromeitem)
  else { return nil }
  var cur = id
  while true {
    if (scene.node(cur)?.flags ?? 0) & SceneFlag.authoredInert != 0 { return true }
    if cur != item.header, (scene.row(cur, .covered) as ExactSceneCovered?)?.whole ?? 0 != 0 {
      return true
    }
    if cur == item.header { break }
    let parent = scene.parent(cur)
    guard parent >= 0 else { return scene.inert(id) }
    cur = UInt32(parent)
  }
  let above = scene.parent(item.header)
  return above >= 0 ? scene.inert(UInt32(above)) : false
}
@MainActor
func remountReleasedReadoutsHook(_ s: SessionView, _ snap: Snapshot) {
  guard let cache = ChromeBarCache.attached(to: s), !cache.releasedReadouts.isEmpty else { return }
  let ids = cache.releasedReadouts
  cache.releasedReadouts.removeAll(keepingCapacity: true)
  var (containers, live, ordered) = (Set<Int64>(), Set<UInt32>(), [UInt32]())
  for id in ids where snap.node(id) != nil {
    guard let v = s.views[id], !chromeOwnsReadoutView(s, id, v) else { continue }
    live.insert(id)
    if let t = s.placement(id)?.0 { containers.insert(t === s ? -1 : Int64(t.tag)) }
  }
  guard !live.isEmpty else { return }
  for c in containers {
    var stack = Array((c >= 0 ? snap.children(UInt32(c)) : s.mountedRoots).reversed())
    while let id = stack.popLast() {
      ordered.append(id)
      if s.views[id] == nil { stack.append(contentsOf: snap.children(id).reversed()) }
    }
  }
  var (lv, ll) = ([ObjectIdentifier: UIView](), [ObjectIdentifier: CALayer]())
  for id in ordered {
    _ = s.mount(
      id, ordering: true, tail: false, framing: live.contains(id), skipOrder: false,
      lastView: &lv, lastLayer: &ll)
  }
}
