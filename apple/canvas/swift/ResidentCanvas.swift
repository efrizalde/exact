import UIKit

#if CANVAS_FIELD_EVENTS
  let exact_session_press = exact_canvas_post_press
  let exact_session_text = exact_canvas_post_text
  let exact_session_native = exact_canvas_post_native
  let exact_session_run_shown = exact_canvas_run_native
  let exact_session_shown_identity = exact_canvas_shown_identity
  let exact_shown_identity_same = exact_canvas_shown_identity_same
  let exact_shown_identity_release = exact_canvas_shown_identity_release
#endif

private final class CanvasWake {
  let source = DispatchSource.makeUserDataAddSource(queue: .main)

  init(_ host: SessionView) {
    source.setEventHandler { [weak host] in
      guard let host else { return }
      host.take()
      #if RESIDENT && IMAGES
        if host.presentationIsSettled {
          host.afterPresentation?()
        }
      #endif
    }
    source.resume()
  }

  deinit { source.cancel() }
}

extension SessionView {
  func makeMountedCanvasSession() throws -> UnsafeMutableRawPointer {
    guard let plan = Bundle.main.url(forResource: "hello", withExtension: "plan") else {
      throw NSError(domain: "embed a compiled plan; rebuild the bundle", code: 1)
    }
    let bytes = try loadDeliveryPlan(self) ?? Data(contentsOf: plan)
    // Use the attached view's display. The backing scale stays fixed for this session.
    let scale = traitCollection.displayScale
    #if RESIDENT
      let id = UInt64.random(in: 1...UInt64.max)
    #else
      let id = identity
    #endif
    let wake = Unmanaged.passRetained(CanvasWake(self)).toOpaque()
    let made = bytes.withUnsafeBytes { buffer in
      exact_host_canvas_session(
        buffer.bindMemory(to: UInt8.self).baseAddress, buffer.count,
        id, Float(viewport.width), Float(viewport.height), font, measureStyledText,
        appLinks(), Double(scale), Int(bitPattern: wake),
        { token in
          guard let raw = UnsafeRawPointer(bitPattern: token) else { return }
          Unmanaged<CanvasWake>.fromOpaque(raw).takeUnretainedValue().source.add(data: 1)
        },
        { token in
          guard let raw = UnsafeRawPointer(bitPattern: token) else { return }
          Unmanaged<CanvasWake>.fromOpaque(raw).release()
        })
    }
    guard let made else {
      throw NSError(domain: "canvas session creation refused; inspect the app log", code: 1)
    }
    keepTurnRecords(made)
    _ = exact_canvas_appearance(made, traitCollection.userInterfaceStyle == .dark)
    #if DEVELOPMENT
      do {
        guard let sites = Bundle.main.url(forResource: "hello", withExtension: "sites") else {
          throw NSError(domain: "embed the development site table; rebuild the bundle", code: 1)
        }
        let table = try Data(contentsOf: sites)
        let accepted = table.withUnsafeBytes {
          exact_session_development_sites(made, $0.bindMemory(to: UInt8.self).baseAddress, $0.count)
        }
        if !accepted {
          throw NSError(domain: stringBytes { exact_session_error(made, $0) }, code: 1)
        }
      } catch {
        exact_session_free(made)
        throw error
      }
    #endif
    return made
  }
}

func settleCanvasPublication(
  _ session: UnsafeMutableRawPointer,
  _ publication: UnsafePointer<ExactSceneAcknowledgement>,
  refused: Bool
) -> Bool {
  exact_canvas_settle(session, publication, refused)
}

final class SceneCanvas: UIView {
  var drawerFailure: String?

  lazy var drawing: CanvasView = {
    precondition(exact_snapshot_admits_canvas())
    let view = CanvasView(frame: .zero)
    view.isUserInteractionEnabled = false
    view.isAccessibilityElement = false
    view.layer.zPosition = -.greatestFiniteMagnitude
    addSubview(view)
    return view
  }()

}

final class CanvasFrame {
  private let raw: UnsafeMutableRawPointer
  let scene: UnsafeMutableRawPointer
  private let count: Int
  let drawingOnly: Bool

  init(_ raw: UnsafeMutableRawPointer) {
    self.raw = raw
    var count = 0
    var drawingOnly = false
    scene = UnsafeMutableRawPointer(mutating: exact_canvas_scene(raw, &count, &drawingOnly))
    self.drawingOnly = drawingOnly
    self.count = count
  }

  deinit { exact_canvas_free(raw) }

  func present(_ host: SessionView, revision: UInt64) {
    guard let snapshot = host.snapshot, snapshot.header.revision == revision else { return }
    #if CANVAS_DEVELOPMENT && CANVAS_ACCEPTANCE
      if count > 0 { host.canvasVisits += host.canvasPixels.excessViews() }
    #endif
    for index in 0..<count {
      #if CANVAS_DEVELOPMENT
        host.canvasVisits += 1
      #endif
      var row = ExactCanvasRow()
      var count = 0
      let commands = exact_canvas_row(raw, index, &row, &count)
      guard snapshot.node(row.node)?.generation == row.generation,
        let canvas = host.views[row.node] as? SceneCanvas
      else { continue }
      let failure = stringBytes { exact_canvas_row_error(raw, index, $0) }
      canvas.drawing.budget = host.canvasBudget
      let box = CGRect(
        x: CGFloat(row.x), y: CGFloat(row.y), width: CGFloat(row.width), height: CGFloat(row.height)
      )
      #if CANVAS_DEVELOPMENT
        let before = canvas.drawing.work
      #endif
      let backingFailure = canvas.drawing.present(
        CanvasPublication(
          box: box, revision: revision,
          commands: UnsafeBufferPointer(start: commands, count: count).lazy.map(runtimeCommand),
          scale: row.scale, reset: row.reset != 0))
      if let backingFailure {
        let message = "Canvas node \(row.node): \(backingFailure)"
        canvas.drawerFailure = message
        NSLog("Exact refused: %@", message)
      } else {
        canvas.drawerFailure = failure.isEmpty ? nil : failure
      }
      #if CANVAS_DEVELOPMENT
        let after = canvas.drawing.work
        host.canvasWork.draws += after.draws - before.draws
        host.canvasWork.marks += after.marks - before.marks
        host.canvasWork.commands += after.commands - before.commands
        host.canvasWork.milliseconds += after.milliseconds - before.milliseconds
      #endif
    }
  }
}

private func runtimeCommand(_ command: ExactCanvasCommand) -> CanvasCommand {
  let (a, b, c, d, x, y) = command.operands
  let point = CGPoint(x: a, y: b)
  let rect = CGRect(x: a, y: b, width: c, height: d)
  switch command.op {
  case ExactCanvasSetTransform:
    return .setTransform(CGAffineTransform(a: a, b: b, c: c, d: d, tx: x, ty: y))
  case ExactCanvasFillColor:
    return .fillColor(CGColor(srgbRed: a / 255, green: b / 255, blue: c / 255, alpha: d))
  case ExactCanvasStrokeColor:
    return .strokeColor(CGColor(srgbRed: a / 255, green: b / 255, blue: c / 255, alpha: d))
  case ExactCanvasLineWidth: return .lineWidth(a)
  case ExactCanvasBeginPath: return .beginPath
  case ExactCanvasMoveTo: return .move(point)
  case ExactCanvasLineTo: return .line(point)
  case ExactCanvasQuadTo: return .quad(control: point, end: CGPoint(x: c, y: d))
  case ExactCanvasCubicTo:
    return .cubic(first: point, second: CGPoint(x: c, y: d), end: CGPoint(x: x, y: y))
  case ExactCanvasClosePath: return .closePath
  case ExactCanvasFill: return .fill(a == 0 ? .winding : .evenOdd)
  case ExactCanvasStroke: return .stroke
  case ExactCanvasFillRect: return .fillRect(rect)
  case ExactCanvasStrokeRect: return .strokeRect(rect)
  case ExactCanvasClearRect: return .clearRect(rect)
  default: preconditionFailure("replay only validated Canvas 2D commands")
  }
}

// Without `delivery.json` the canvas reads its bundled plan; `Links.swift`'s hook outranks this.
@inline(__always)
private func loadDeliveryPlan<T: UIView>(_: T) -> Data? { nil }
