@MainActor
private func checkDisplayNoneOwnership() {
  let host = SessionView(frame: .zero)
  host.session = Unmanaged.passUnretained(host).toOpaque()
  host.snapshot = Snapshot()
  host.snapshot!.shadows = [3]
  var number: UInt64 = 0
  func update(_ state: UInt32) {
    host.snapshot?.authored = [
      1: ExactSceneAuthored(state: state), 2: ExactSceneAuthored(state: state),
    ]
    try! host.apply(
      makeRevision(&number, whole: number == 0, roots: [1, 2, 3]) { rev, add in
        add(1, .text, 0, 0, 0, 50, 20, [])
        add(2, .text, 0, 0, 20, 50, 20, [])
        add(3, .box, SceneFlag.nativeHover, 0, 0, 240, 120, [])
        rev.dialogs = [ExactSceneDialog(node: 3, commanded: 1)]
      })
    precondition(host.views[3]!.isHidden)
    precondition(appOuterShadowCarriers(host, 3).isEmpty, "closed dialog forced a shadow pass")
  }
  update(0)
  let first = host.views[1]!
  let second = host.views[2]!
  second.isHidden = true
  update(macDisplayNoneMask)
  update(macDisplayNoneMask)
  precondition(first.isHidden && second.isHidden)
  for scale: Float in [0, 1] {
    try! host.apply(
      makeRevision(&number, whole: false, roots: [1, 2, 3]) { rev, _ in
        rev.transforms = [1, 2, 3].map { ExactSceneTransform(node: $0, scale: scale) }
        rev.raising = [1, 2, 3]
      })
    precondition(first.isHidden && second.isHidden && host.views[3]!.isHidden, "scale \(scale)")
  }
  update(0)
  precondition(!first.isHidden && second.isHidden)
}

@MainActor
private func checkRouteVisibility() {
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 240, height: 120))
  host.session = Unmanaged.passUnretained(host).toOpaque()
  host.snapshot = Snapshot()
  host.snapshot!.shadows = [1, 2]
  var number: UInt64 = 0
  func update(_ order: [UInt32], display: UInt32? = nil, scale: Float? = nil) {
    let whole = number == 0
    let revision = makeRevision(&number, whole: whole, roots: [1, 2]) { rev, add in
      rev.entries = order.map { ExactSceneEntry(node: $0) }
      if let display {
        host.snapshot!.authored[1] = ExactSceneAuthored(state: display)
        rev.presented.append(1)
      }
      if let scale {
        rev.transforms = [ExactSceneTransform(node: 1, scale: scale)]
        rev.raising = [1]
      }
      if whole {
        add(1, .box, 0, 0, 0, 240, 120, [])
        add(2, .box, 0, 0, 0, 240, 120, [])
      }
    }
    try! host.apply(revision)
  }
  func check(_ visible: UInt32?) {
    for id: UInt32 in [1, 2] {
      let view = host.views[id]!
      let mounted = appOuterShadowCarriers(host, id).filter { $0.superview === host }
      precondition(view.isHidden == (id != visible), "revision \(number), root \(id)")
      precondition(
        mounted.count == (id == visible ? 1 : 0), "shadow at revision \(number), root \(id)")
    }
  }
  update([2, 1], display: macDisplayNoneMask)
  check(nil)
  update([], display: 0)
  check(1)
  update([1, 2])
  check(2)
  update([], display: macDisplayNoneMask)
  check(2)
  update([2, 1])
  check(nil)
  update([], display: 0)
  check(1)
  update([], scale: 0)
  check(nil)
  update([], display: macDisplayNoneMask, scale: 1)
  check(nil)
  update([], display: 0)
  check(1)
}

@MainActor
private func checkHiddenContainer() {
  let host = SessionView(frame: .zero)
  host.session = Unmanaged.passUnretained(host).toOpaque()
  host.snapshot = Snapshot()
  var number: UInt64 = 0
  func update(_ hidden: Bool) {
    let whole = number == 0
    host.snapshot!.authored[1] = hidden ? ExactSceneAuthored(state: macDisplayNoneMask) : nil
    try! host.apply(
      makeRevision(&number, whole: whole, roots: [1]) { rev, add in
        rev.presented = [1]
        if whole {
          add(1, .box, 0, 0, 0, 0, 0, [2])
          add(2, .text, 0, 0, 0, 50, 20, [])
        }
      })
  }
  update(false)
  let label = host.views[2]!
  precondition(label.superview === host)
  update(true)
  precondition(label.isHiddenOrHasHiddenAncestor, "display none on a layout-only parent")
  update(false)
  precondition(label.superview === host && !label.isHiddenOrHasHiddenAncestor)
  precondition(host.hiddenByScene.isEmpty)
}

@MainActor
private func checkInheritedState(_ host: SessionView, _ revNum: inout UInt64) {
  try! host.apply(
    makeRevision(&revNum, whole: true, roots: [1]) { _, add in
      add(1, .box, 0, 0, 0, 240, 100, [2])
      add(2, .box, 0, 0, 0, 240, 100, [3])
      add(3, .scroll, SceneFlag.scrolls, 0, 0, 240, 100, [4, 5])
      add(4, .text, 0, 0, 0, 40, 20, [])
      add(5, .pressable, SceneFlag.pressable, 0, 30, 80, 30, [])
    })
  let scroller = host.views[3] as! SceneScrollView
  let label = host.views[4] as! SceneTextView
  let action = host.views[5] as! SceneBoxView
  precondition(host.views[2] == nil)
  for (blocked, reader) in [(true, false), (false, false), (true, true)] {
    if reader { label.addSubview(NSView()) }
    try! host.apply(
      makeRevision(&revNum, whole: false, roots: [1]) { _, add in
        add(1, .box, blocked ? SceneFlag.authoredInert : 0, 0, 0, 240, 100, [2])
      })
    precondition(
      scroller.isAccessibilityElement() != blocked && label.axHidden == blocked,
      "scroll or text visibility did not follow inertness")
    precondition(
      action.isDisabled == blocked && action.isAccessibilityEnabled() != blocked,
      "button enablement did not follow inertness")
    let placements = reader ? 1 : 0
    precondition(
      label.configurations == 1 + placements && host.lastApplyPlacementCount == placements,
      "inherited state caused \(host.lastApplyPlacementCount) placements")
  }
}
