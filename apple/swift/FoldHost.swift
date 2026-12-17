import ObjectiveC
import UIKit

private final class FoldHostAssocKey {
  static let token = FoldHostAssocKey()
}

/// Opt-in session-owned foldable posture and layout-region sampler (`LLP 1245.000` S1; `P9`, `P12`).
///
/// Linked only into plans that read `exactViewport` fold/segments, `env(viewport-segment-*)`,
/// `env(-exact-*)`, or `route_splits`. Attached to `SessionView` via associated object so
/// non-fold apps carry zero stored properties and zero `#if` guards.
@MainActor
final class FoldHost {
  private weak var view: SessionView?
  private var installedInteraction: UIInteraction?
  private var last: (sample: ExactViewportSample, keyboardGap: Float)?
  private var stopBarObservation: (() -> Void)?
  private var lastDocument: [ExactNativeBand]?
  private var hinge = Hinge()
  private var retryPending = false

  struct Hinge {
    var bent: Bool? {
      didSet { if bent != oldValue { remaining = 5 } }
    }
    private var remaining = 0

    mutating func needsRetry(active: Bool) -> Bool {
      guard let bent, bent != active, remaining > 0 else { return false }
      remaining -= 1
      return true
    }
  }

  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(FoldHostAssocKey.token).toOpaque())
  }

  static func attached(to view: SessionView) -> FoldHost? {
    objc_getAssociatedObject(view, assocKey()) as? FoldHost
  }

  @discardableResult
  static func ensure(on view: SessionView) -> FoldHost {
    if let existing = attached(to: view) { return existing }
    let host = FoldHost(view: view)
    objc_setAssociatedObject(view, assocKey(), host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }

  static func detach(from view: SessionView) {
    guard let host = attached(to: view) else { return }
    host.teardown()
    objc_setAssociatedObject(view, assocKey(), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  private init(view: SessionView) {
    self.view = view
    observeViewportPreferences(view, active: true)
    stopBarObservation = watchDocumentEdge(view)
    if let interaction = Self.hingeInteraction({ [weak self] bent in
      self?.hinge.bent = bent
      self?.view?.scheduleViewportUpdate()
    }) {
      view.addInteraction(interaction)
      installedInteraction = interaction
    }
  }

  private func teardown() {
    stopBarObservation?()
    stopBarObservation = nil
    if let view { observeViewportPreferences(view, active: false) }
    if let installedInteraction { view?.removeInteraction(installedInteraction) }
    installedInteraction = nil
    view = nil
  }

  static func continuousFold() -> ExactViewportFold {
    var fold = ExactViewportFold()
    fold.cols = 1
    fold.rows = 1
    return fold
  }

  static func sampleRegions(of view: UIView) -> ExactLayoutRegions {
    var out = ExactLayoutRegions()
    if #available(iOS 26.0, *) {
      func edges(_ y: UIEdgeInsets, _ x: UIEdgeInsets) -> (Float, Float, Float, Float) {
        (Float(y.top), Float(x.right), Float(y.bottom), Float(x.left))
      }
      let saH = view.edgeInsets(for: .safeArea(cornerAdaptation: .horizontal))
      let saV = view.edgeInsets(for: .safeArea(cornerAdaptation: .vertical))
      let margins = view.edgeInsets(for: .margins())
      let marginsH = view.edgeInsets(for: .margins(cornerAdaptation: .horizontal))
      let marginsV = view.edgeInsets(for: .margins(cornerAdaptation: .vertical))
      let readable = view.edgeInsets(for: .readableContent())
      let readableH = view.edgeInsets(for: .readableContent(cornerAdaptation: .horizontal))
      let readableV = view.edgeInsets(for: .readableContent(cornerAdaptation: .vertical))
      out.present = true
      out.edges.0 = edges(saV, saH)
      out.edges.1 = edges(margins, margins)
      out.edges.2 = edges(marginsV, marginsH)
      out.edges.3 = edges(readable, readable)
      out.edges.4 = edges(readableV, readableH)
    }
    return out
  }

  /// Divide `bounds` against vertical/horizontal division hinge rects in view coordinates into a
  /// canonical row-major `ExactViewportFold` (`LLP 1245.000` S1).
  static func computeFold(
    bounds: CGRect,
    divisions: [(frame: CGRect, active: Bool)],
    hingeFolded: Bool
  ) -> ExactViewportFold {
    let w = max(CGFloat(0), bounds.width)
    let h = max(CGFloat(0), bounds.height)
    guard w > 0, h > 0 else { return continuousFold() }
    var xSplit: (start: CGFloat, end: CGFloat)?
    var ySplit: (start: CGFloat, end: CGFloat)?
    var folded = hingeFolded
    // UIKit also describes the crease while flat. Only active regions divide content.
    for div in divisions where div.active {
      let f = div.frame
      guard f.origin.x.isFinite, f.origin.y.isFinite, f.width.isFinite, f.height.isFinite,
        f.size.width >= 0, f.size.height >= 0, f.width > 0 || f.height > 0
      else { continue }
      folded = true
      // The hinge can miss a child viewport. Test overlap along the band
      // separately so a zero-width crease can still cut across the view.
      let relX = f.minX - bounds.minX
      let relY = f.minY - bounds.minY
      if f.height >= f.width {
        if xSplit == nil, f.maxY > bounds.minY, f.minY < bounds.maxY,
          relX > 0, relX + f.width < w
        {
          xSplit = (relX, relX + f.width)
        }
      } else if ySplit == nil, f.maxX > bounds.minX, f.minX < bounds.maxX,
        relY > 0, relY + f.height < h
      {
        ySplit = (relY, relY + f.height)
      }
    }
    var xSpans: [(CGFloat, CGFloat)] = [(0, w)]
    var ySpans: [(CGFloat, CGFloat)] = [(0, h)]
    var fold = continuousFold()
    if let xs = xSplit, xs.start > 0, xs.end < w {
      xSpans = [(0, xs.start), (xs.end, w - xs.end)]
      fold.hinge_x = Float(xs.start)
      fold.hinge_w = Float(max(0, xs.end - xs.start))
    }
    if let ys = ySplit, ys.start > 0, ys.end < h {
      ySpans = [(0, ys.start), (ys.end, h - ys.end)]
      fold.hinge_y = Float(ys.start)
      fold.hinge_h = Float(max(0, ys.end - ys.start))
    }
    let total = xSpans.count * ySpans.count
    fold.cols = UInt8(xSpans.count)
    fold.rows = UInt8(ySpans.count)
    fold.separating = total > 1
    fold.posture = folded ? 1 : 0
    if total > 1 {
      fold.segment_count = UInt8(total)
      var idx = 0
      for (ry, rh) in ySpans {
        for (rx, rw) in xSpans {
          let seg = ExactSegmentRect(
            x: Float(rx), y: Float(ry), width: Float(rw), height: Float(rh))
          switch idx {
          case 0: fold.segments.0 = seg
          case 1: fold.segments.1 = seg
          case 2: fold.segments.2 = seg
          case 3: fold.segments.3 = seg
          default: break
          }
          idx += 1
        }
      }
    }
    return fold
  }

  func sampleFold(of view: UIView) -> ExactViewportFold {
    if let divisions = Self.divisions(of: view) {
      // UIKit can change division activity after the last hinge callback without resizing.
      if !retryPending && hinge.needsRetry(active: divisions.contains { $0.active }) {
        retryPending = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak self] in
          guard let self else { return }
          self.retryPending = false
          self.view?.scheduleViewportUpdate()
        }
      }
      return Self.computeFold(
        bounds: view.bounds, divisions: divisions, hingeFolded: hinge.bent == true)
    }
    return Self.continuousFold()
  }

  static func sampleKeyboardHeight(of view: UIView) -> Float {
    if let host = view.superview, let kbMinY = openKeyboardMinY(in: host),
      host.bounds.maxY.isFinite, kbMinY < host.bounds.maxY
    {
      return Float(max(0, host.bounds.maxY - kbMinY))
    }
    return 0
  }

  static func keyboardGap(of view: UIView, height: Float) -> Float {
    guard let host = view.superview else { return 0 }
    return min(height, Float(max(0, host.bounds.maxY - view.frame.maxY)))
  }

  private static func sameRegions(_ a: ExactLayoutRegions, _ b: ExactLayoutRegions) -> Bool {
    guard a.present == b.present else { return false }
    if !a.present { return true }
    return a.edges.0 == b.edges.0 && a.edges.1 == b.edges.1 && a.edges.2 == b.edges.2
      && a.edges.3 == b.edges.3 && a.edges.4 == b.edges.4
  }

  private static func sameSegment(_ a: ExactSegmentRect, _ b: ExactSegmentRect) -> Bool {
    a.x == b.x && a.y == b.y && a.width == b.width && a.height == b.height
  }

  private static func sameFold(_ a: ExactViewportFold, _ b: ExactViewportFold) -> Bool {
    a.posture == b.posture && a.cols == b.cols && a.rows == b.rows
      && a.separating == b.separating && a.hinge_x == b.hinge_x && a.hinge_w == b.hinge_w
      && a.hinge_y == b.hinge_y && a.hinge_h == b.hinge_h && a.segment_count == b.segment_count
      && sameSegment(a.segments.0, b.segments.0) && sameSegment(a.segments.1, b.segments.1)
      && sameSegment(a.segments.2, b.segments.2) && sameSegment(a.segments.3, b.segments.3)
  }

  func needsReport(for view: SessionView) -> Bool {
    guard let last else { return true }
    let regions = Self.sampleRegions(of: view)
    let fold = sampleFold(of: view)
    let kb = Self.sampleKeyboardHeight(of: view)
    let gap = Self.keyboardGap(of: view, height: kb)
    return (viewportPreferences(view) | arrangementCapability(view) | splitPreference(view))
      != last.sample.preferences
      || !Self.sameRegions(regions, last.sample.regions) || !Self.sameFold(fold, last.sample.fold)
      || kb != last.sample.keyboard_height || gap != last.keyboardGap
      || documentBands(view, matching: lastDocument) != nil
  }

  func sendSample(
    session: UnsafeMutableRawPointer,
    view: SessionView,
    size: CGSize,
    font: Float,
    insets: ExactSafeAreaInsets
  ) -> Int32 {
    let regions = Self.sampleRegions(of: view)
    let fold = sampleFold(of: view)
    let kb = Self.sampleKeyboardHeight(of: view)
    let gap = Self.keyboardGap(of: view, height: kb)
    var sample = ExactViewportSample(
      width: Float(size.width),
      height: Float(size.height),
      font: font,
      safe_area: insets,
      regions: regions,
      keyboard_height: kb,
      fold: fold,
      preferences: viewportPreferences(view) | arrangementCapability(view) | splitPreference(view)
    )
    let document = documentBands(view, matching: nil)
    let result: Int32
    if let document {
      result = document.withUnsafeBufferPointer { entries in
        exact_session_resize_placed_chain(session, &sample, gap, entries.baseAddress, entries.count)
      }
    } else {
      result = exact_session_resize_placed(session, &sample, gap)
    }
    if result >= 0 {
      lastDocument = document
      if kb != (last?.sample.keyboard_height ?? 0) || gap != (last?.keyboardGap ?? 0) {
        refreshOwnerKeyboards(view)
      }
      last = (sample, gap)
    }
    return result
  }

  static func columnFrames(
    session: UnsafeMutableRawPointer?,
    activeCols: [UInt32],
    height: CGFloat
  ) -> [CGRect] {
    guard let session, !activeCols.isEmpty else { return [] }
    var buffer = [ExactColumnRect](repeating: ExactColumnRect(), count: 4)
    let count = buffer.withUnsafeMutableBufferPointer { ptr in
      exact_session_column_rects(session, ptr.baseAddress, ptr.count)
    }
    guard count >= activeCols.count else { return [] }
    var byColumn: [UInt32: CGRect] = [:]
    for row in buffer.prefix(count) where row.visible {
      byColumn[row.column] = CGRect(
        x: CGFloat(row.x_px), y: 0, width: CGFloat(row.width_px), height: height
      )
    }
    let frames = activeCols.compactMap { byColumn[$0] }
    return frames.count == activeCols.count ? frames : []
  }
}

@inline(__always) private func refreshOwnerKeyboards<T: UIView>(_: T) {}

// Products with no preference reads omit the observers and UIKit queries.
@inline(__always) private func viewportPreferences<T: UIView>(_: T) -> UInt32 { 0 }
@inline(__always) private func watchDocumentEdge<T: UIView>(_: T) -> (() -> Void)? { nil }

@inline(__always) private func observeViewportPreferences<T: UIView>(_: T, active: Bool) {}

@inline(__always) private func splitPreference<T: UIView>(_: T) -> UInt32 { 0 }

@inline(__always) private func arrangementCapability<T: UIView>(_: T) -> UInt32 { 0 }

@inline(__always)
private func documentBands<T: UIView>(_ view: T, matching previous: [ExactNativeBand]?)
  -> [ExactNativeBand]?
{ nil }
