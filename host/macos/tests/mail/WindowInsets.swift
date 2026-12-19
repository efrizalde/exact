private final class MeasuredContent: NSView {
  var reads = 0
  override var safeAreaInsets: NSEdgeInsets {
    reads += 1
    return NSEdgeInsets(top: 21, left: 8, bottom: 5, right: 13)
  }
}

@MainActor private func checkWindowSample() {
  let window = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: 360, height: 280),
    styleMask: [.borderless], backing: .buffered, defer: false)
  let content = MeasuredContent(frame: window.contentView!.bounds)
  window.contentView = content
  let source = WindowSource()
  let safe = content.safeAreaInsets
  let before = content.reads
  let shared = source.sample(content, safe: safe)
  precondition(shared.frames?.safe == SIMD4<Float>(21, 13, 5, 8))
  precondition(content.reads == before, "read the content view again for the same sample")

  let child = NSView(frame: content.bounds.insetBy(dx: 40, dy: 60))
  content.addSubview(child)
  let separate = source.sample(child, safe: NSEdgeInsets())
  precondition(separate.frames?.safe == SIMD4<Float>(21, 13, 5, 8))
  precondition(separate.frames?.content != separate.frames?.session)
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, let content = window.contentView,
      macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }

    checkWindowSample()
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func height(_ name: String) -> Float {
      find(name).flatMap { host.snapshot?.node($0)?.height } ?? -1
    }
    func verify(_ cover: Bool) {
      let content = window.contentView!
      let deadline = Date().addingTimeInterval(5)
      while true {
        let top = max(
          0, content.convert(content.bounds, to: nil).maxY - window.contentLayoutRect.maxY)
        let displayTop = window.screen?.safeAreaInsets.top
        let screen = displayTop ?? 1
        let safe = host.safeAreaInsets.top
        let readout = find("readout").flatMap { host.snapshot?.text($0) } ?? ""
        let native = find("native").flatMap { host.snapshot?.text($0) } ?? ""
        let expectedReadout = "\(Int(top.rounded())),\(Int(screen.rounded()))"
        let nativeExpected = [top, displayTop ?? -1, safe, content.safeAreaInsets.top].map {
          String(Int($0.rounded()))
        }.joined(
          separator: ",")
        if window.styleMask.contains(.fullSizeContentView) == cover,
          cover ? top > 0 : top == 0,
          height("content") == Float(top), height("screen") == Float(screen),
          native == nativeExpected, readout == expectedReadout,
          height("view") == Float(safe), find("toggle") != nil
        {
          guard let badge = find("badge").flatMap({ host.views[$0] }),
            let sample = find("sample"), host.performAccessiblePress(sample)
          else { fatalError("missing badge or sample action") }
          let rect = host.convert(badge.bounds, from: badge)
          let expected = [rect.minX, rect.minY, rect.width, rect.height]
            .map { String(Int($0.rounded())) }.joined(separator: ",")
          func answer() -> String { find("answer").flatMap { host.snapshot?.text($0) } ?? "" }
          while answer() != expected {
            if Date() > deadline { fatalError("AppKit \(expected), frame \(answer())") }
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
          }
          return
        }
        if Date() > deadline {
          fatalError(
            "cover \(cover), native \(native) expected \(nativeExpected), readout \(readout), expected \(top), \(screen), \(safe), got \(height("content")), \(height("screen")), \(height("view"))"
          )
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func toggle() {
      guard let id = find("toggle"), host.performAccessiblePress(id) else { fatalError("toggle") }
    }
    verify(false)
    guard let port = find("port").flatMap({ host.views[$0] as? SceneScrollView }),
      let adjust = find("adjust")
    else { fatalError("missing scroll settings") }
    func measured(_ id: String = "adjusted") -> String {
      find(id).flatMap { host.snapshot?.text($0) } ?? ""
    }
    func rect(_ r: CGRect) -> String {
      [r.origin.x, r.origin.y, r.width, r.height].map { String(Int($0.rounded())) }.joined(
        separator: ",")
    }
    func native() -> String {
      let edges = port.contentView.contentInsets
      return [edges.top, edges.right, edges.bottom, edges.left].map { String(Int($0)) }.joined(
        separator: ",")
    }
    for (index, active) in [false, true, false].enumerated() {
      if index != 0 { precondition(host.performAccessiblePress(adjust)) }
      let inset = active ? NSEdgeInsets(top: 12, left: 6, bottom: 14, right: 4) : NSEdgeInsets()
      let track = active ? NSEdgeInsets(top: 6, left: 2, bottom: 3, right: 7) : NSEdgeInsets()
      let deadline = Date().addingTimeInterval(5)
      while !NSEdgeInsetsEqual(port.contentView.contentInsets, inset)
        || !NSEdgeInsetsEqual(port.scrollerInsets, track) || measured() != native()
        || measured("frame-guide") != rect(port.bounds)
        || measured("content-guide") != rect(port.documentView?.frame ?? .zero)
      {
        if Date() > deadline {
          fatalError(
            "scroll settings \(active), clip \(port.contentView.contentInsets), scrollers \(port.scrollerInsets), measured \(measured())"
          )
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    toggle()
    verify(true)
    let original = host.additionalSafeAreaInsets
    var extra = original
    extra.top += 37
    host.additionalSafeAreaInsets = extra
    verify(true)
    precondition(height("view") != height("content"))
    window.toolbar = NSToolbar(identifier: "InsetTest")
    verify(true)
    window.toolbar = nil
    host.additionalSafeAreaInsets = original
    verify(true)
    toggle()
    verify(false)

    let root = NSView(frame: content.bounds)
    window.contentView = root
    host.frame = root.bounds.insetBy(dx: 40, dy: 100)
    root.addSubview(host)
    let frame = host.frame
    let layout = window.contentLayoutRect
    for top: CGFloat in [0, 28, 70, 130, 37, 0] {
      root.additionalSafeAreaInsets.top = top
      verify(false)
      precondition(window.contentLayoutRect == layout && host.frame == frame)
      precondition(root.safeAreaInsets.top == top && host.safeAreaInsets.top == max(0, top - 100))
    }
  }
}
