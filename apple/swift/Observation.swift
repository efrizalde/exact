import UIKit

func rect(_ r: CGRect) -> [Double] {
  guard !r.isNull else { return [0.0, 0.0, 0.0, 0.0] }
  return [r.minX, r.minY, r.width, r.height].map { $0.isFinite ? Double($0) : 0.0 }
}
#if OBSERVATION
  @MainActor @inline(__always)
  private func probeOrientation<T: UIViewController>(
    _ controller: T, write: ([String: Any]) -> Void
  ) -> Bool { false }

  // The tree records the first content commit and the proxy from process start to the first
  // display-link target timestamp after it. Measuring presentation requires an outside observer.
  final class FrameObserver: NSObject {
    weak var controller: ScreenController?
    var link: CADisplayLink?
    var commit: CFRunLoopObserver?
    var proxy: [String: Any] = [:]
    var ticks = 0
    var before: [[String: Any]] = []
    #if VIEWPORT && DEVELOPMENT
      private var viewportSample = ViewportSample.portrait
      private var viewportSampleStart = CACurrentMediaTime()
      private var viewportPortraitRequested = false
      private var viewportError: String?
      #if RESIDENT
        private var viewportArmed = false
      #endif
    #endif
    #if ACCEPTANCE
      var acceptanceState: [AnyObject] = []
      func acceptanceObject<T: AnyObject>(_: T.Type, create: () -> T) -> T {
        if let existing = acceptanceState.first(where: { $0 is T }) as? T { return existing }
        let created = create()
        acceptanceState.append(created)
        return created
      }
    #endif
    #if NAVIGATION && !RESIDENT
      var walk: [[String: Any]] = [], walkStart = CACurrentMediaTime(), walkKeyboard: WalkKeyboard?,
        walkNext = 0
    #endif
    init(controller: ScreenController) { self.controller = controller }
    deinit {
      link?.invalidate()
      if let commit = commit { CFRunLoopObserverInvalidate(commit) }
    }
    func start() {
      commit = afterFrameCommit { [weak self] in
        guard let self = self else { return }
        self.link = CADisplayLink(target: self, selector: #selector(self.frame(_:)))
        self.link?.add(to: .main, forMode: .common)
      }
    }
    func document(_ name: String) -> URL {
      FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        .appendingPathComponent(name)
    }
    @MainActor @objc func frame(_ link: CADisplayLink) {
      if proxy.isEmpty {
        // targetTimestamp is on the media clock; the offset carries it to the process start's.
        let target = link.targetTimestamp + Date().timeIntervalSince1970 - CACurrentMediaTime()
        proxy = [
          "processStartUnix": exact_process_start(), "presentTargetUnix": target,
          "launchProxyMs": (target - exact_process_start()) * 1000,
          "launchProxyBoundary":
            "process start to the targetTimestamp of the first display-link callback after the first content commit; in-process proxy",
        ]
        reportLaunchMark()
      }
      ticks += 1
      if argument("--tree") == nil {
        link.invalidate()
        self.link = nil
        return
      }
      // Later ticks give the system time to present before the checks screenshot from outside.
      guard ticks >= 3, let controller = controller, let name = argument("--tree") else { return }
      #if ACCEPTANCE
        if readPagingFixture(controller) { return }
      #endif
      #if VIEWPORT && DEVELOPMENT
        if CommandLine.arguments.contains("--safe-area-work") {
          sampleViewport(controller, name)
          return
        }
      #endif
      #if NAVIGATION && !RESIDENT
        if navigationWalk(controller) { return }
      #endif
      #if ACCEPTANCE
        if readSceneAdmission(controller, name) { return }
      #endif
      if probeOrientation(
        controller,
        write: { sample in
          link.invalidate()
          self.link = nil
          writeRecord(name, sample)
        })
      {
        return
      }
      let freeing = CommandLine.arguments.contains("--free-first") && controller.sessions.count == 2
      if freeing && before.isEmpty {
        // Both sessions are written, then held until the check has captured them on screen.
        before = controller.sessions.map { $0.observation() }
        write(name, controller)
      } else if freeing {
        guard FileManager.default.fileExists(atPath: document(name + ".free").path) else { return }
        let first = controller.sessions.removeFirst()
        first.dispose()
        first.removeFromSuperview()
        ticks = 0
      } else {
        link.invalidate()
        self.link = nil
        write(before.isEmpty ? name : "after-" + name, controller)
      }
    }
    func write(_ name: String, _ controller: ScreenController) {
      var data: [String: Any] = [
        "sessions": controller.sessions.map { $0.observation() }, "beforeFree": before,
        "contentArea": rect(controller.view.safeAreaLayoutGuide.layoutFrame),
        "scale": controller.view.window?.screen.scale ?? 1,
      ]
      #if NAVIGATION && !RESIDENT
        if !walk.isEmpty { data["walk"] = walk }
      #endif
      #if ACCEPTANCE
        mergeSceneAdmissionObservation(into: &data, controller)
      #endif
      data.merge(proxy) { kept, _ in kept }
      writeRecord(name, data)
    }
    private func writeRecord(_ name: String, _ data: [String: Any]) {
      do {
        guard !name.contains("/") else {
          throw NSError(domain: "--tree requires a document filename", code: 1)
        }
        let bytes = try JSONSerialization.data(withJSONObject: data, options: [.sortedKeys])
        try bytes.write(to: document(name), options: .atomic)
      } catch { NSLog("tree write refused: %@", String(describing: error)) }
    }
  }
  #if VIEWPORT && DEVELOPMENT
    private enum ViewportSample: String {
      case portrait, unchanged, landscape, plain, inset, repeated
    }
    extension FrameObserver {
      private func sampleViewport(_ controller: ScreenController, _ name: String) {
        #if RESIDENT
          if !viewportArmed {
            viewportArmed = FileManager.default.fileExists(atPath: document(name + "-ready").path)
            ticks = 0
            return
          }
        #endif
        guard let session = controller.sessions.first, let raw = session.session,
          let snapshot = session.snapshot, snapshot.header.revision > 0,
          session.acknowledgement == nil, let window = session.window,
          let scene = window.windowScene, controller.transitionCoordinator == nil
        else { return }
        let landscape = window.bounds.width > window.bounds.height
        if viewportSample == .portrait && landscape {
          if !viewportPortraitRequested {
            viewportPortraitRequested = true
            scene.requestGeometryUpdate(.iOS(interfaceOrientations: .portrait)) {
              [weak self] error in
              self?.viewportError = error.localizedDescription
            }
          }
          if viewportError == nil { return }
        }
        if viewportSample == .landscape && !landscape && viewportError == nil { return }
        let step = viewportSample
        let milliseconds = (CACurrentMediaTime() - viewportSampleStart) * 1000
        let geometry = session.safeAreaGeometry(window)
        let readers = snapshot.all.filter { snapshot.name($0) == "Inset reader" }.count
        let work: [String: Any] = [
          "updates": session.operationWork["viewport-updates", default: 0],
          "takes": session.operationWork["viewport-takes", default: 0],
          "layouts": exact_session_viewport_layout_pass(raw),
          "revisions": snapshot.header.revision,
          "readers": readers,
          "insetTop": session.viewportInsets.top,
          "milliseconds": milliseconds,
        ]
        writeRecord(
          name + "-" + step.rawValue,
          [
            "admission": geometry, "viewportWork": work,
            "rotationError": viewportError as Any, "refusal": session.failure?.text ?? "",
          ])
        ticks = 0
        viewportSampleStart = CACurrentMediaTime()
        switch step {
        case .portrait:
          viewportSample = .unchanged
          session.safeAreaInsetsDidChange()
        case .unchanged:
          viewportSample = .landscape
          scene.requestGeometryUpdate(.iOS(interfaceOrientations: .landscapeRight)) {
            [weak self] error in
            self?.viewportError = error.localizedDescription
          }
        case .landscape:
          viewportSample = .plain
          session.views.values.compactMap { $0 as? UIButton }.first {
            $0.accessibilityLabel == "Show plain"
          }?.sendActions(for: .touchUpInside)
        case .plain:
          viewportSample = .inset
          controller.additionalSafeAreaInsets.top += 11
        case .inset:
          viewportSample = .repeated
          session.safeAreaInsetsDidChange()
        case .repeated:
          link?.invalidate()
          link = nil
        }
      }
    }
  #endif
  #if ACCEPTANCE || (VIEWPORT && DEVELOPMENT)
    extension SessionView {
      func safeAreaGeometry(_ window: UIWindow) -> [String: Any] {
        let scroll = views.values.first { $0 is UIScrollView }
        let content = views.values.first { $0.accessibilityLabel == "Scroll content" }
        let scrollFrame = scroll.map { $0.convert($0.bounds, to: window) } ?? .zero
        let contentFrame = content.map { $0.convert($0.bounds, to: window) } ?? .zero
        let insets = safeAreaInsets
        return [
          "window": rect(window.bounds), "scroll": rect(scrollFrame), "marker": rect(contentFrame),
          "safeArea": [insets.top, insets.right, insets.bottom, insets.left],
          "padding": [
            contentFrame.minY - scrollFrame.minY, scrollFrame.maxX - contentFrame.maxX,
            scrollFrame.maxY - contentFrame.maxY, contentFrame.minX - scrollFrame.minX,
          ],
        ]
      }
    }
  #endif
#endif
