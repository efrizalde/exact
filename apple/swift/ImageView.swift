import UIKit

final class SceneImageView: UIImageView {
  #if IMAGE_CONTROL_HIT
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
      // A picture inside a control contributes its pixels and size. The enclosing control takes the tap.
      var ancestor = superview
      while let view = ancestor {
        if view is UIControl { return false }
        ancestor = view.superview
      }
      return super.point(inside: point, with: event)
    }
  #endif
  weak var edgeBinding: NSLayoutConstraint?
  private var backdrop: (UIView, UIImageView)?
  var imageEdges: UInt32 = 0 {
    didSet { if imageEdges != oldValue { remountEdges() } }
  }
  override var preferredSymbolConfiguration: UIImage.SymbolConfiguration? {
    didSet { backdrop?.1.preferredSymbolConfiguration = preferredSymbolConfiguration }
  }
  private var lastBlurBounds: CGSize = .zero
  var imageBlur: (radius: CGFloat, render: (UIImage, CGSize, UIView.ContentMode) -> UIImage?)? {
    didSet { refreshBitmap() }
  }
  // Keep the decoded pixels so clearing either effect restores the other.
  var displayedImage: UIImage? {
    didSet { refreshBitmap() }
  }
  private func refreshBitmap() {
    lastBlurBounds = bounds.size
    var image = displayedImage
    if let blur = imageBlur, let original = image, !bounds.isEmpty {
      image = blur.render(original, bounds.size, contentMode) ?? original
    }
    if kind == 1, authoredTint != nil { image = image?.withRenderingMode(.alwaysTemplate) }
    if let backdrop { backdrop.1.image = image } else { super.image = image }
  }
  override func didMoveToWindow() {
    super.didMoveToWindow()
    if imageEdges != 0 && (window == nil || backdrop == nil) { remountEdges() }
  }
  override func didMoveToSuperview() {
    super.didMoveToSuperview()
    if imageEdges != 0 { remountEdges() }
  }
  private func remountEdges() {
    backdrop?.0.removeFromSuperview()
    backdrop = mountImageEdges(self, imageEdges)
    backdrop?.1.preferredSymbolConfiguration = preferredSymbolConfiguration
    if backdrop != nil { super.image = nil }
    refreshBitmap()
    updateMode()
  }

  #if VECTORS
    weak var templateCatalogue: VectorCatalogue?
    private func template(_ size: CGSize) -> UIImage? {
      templateCatalogue?.templateImage(
        source, points: max(17, size.width, size.height),
        scale: max(1, traitCollection.displayScale))
    }
  #endif
  private weak var loader: ImageLoader?
  private var interest: (URL, UUID)?
  private var assetInterest: (NSString, UUID)?
  var hasActiveImageInterest: Bool { interest != nil }
  var hasDeferredLazyLoad: Bool { deferredLazyLoad }
  private var deferredLazyLoad = false
  private var deferredLazySize: CGSize?
  private var lazyLoading = false
  private var identity = UUID()
  private var source = "", label: String?, kind: UInt32 = 0, fit: UInt32 = 0
  var loadedKind: UInt32 { kind }
  private var symbolFont: UIFont?
  private var pixels = CGSize.zero, natural = CGSize.zero
  var nearbySpec: (url: URL, pixels: CGSize, fit: UInt32, scale: CGFloat)? {
    guard kind == 0, !lazyLoading, pixels != .zero, let url = URL(string: source),
      url.scheme == "https" || url.scheme == "http", url.host != nil
    else { return nil }
    return (url, pixels, fit, window?.screen.scale ?? UIScreen.main.scale)
  }
  private var loadPriority: ImagePriority = .visible
  var renewed = false
  #if ACCEPTANCE
    weak var mountProbe: AnyObject?
  #endif
  #if DEVELOPMENT
    private var loadFailure = ""
    private func clearLoadFailure() { loadFailure = "" }
  #else
    private func clearLoadFailure() {}
  #endif
  private var onNatural: ((CGSize?) -> Void)?
  private var decodedOnMain = false
  private var authoredTint: UIColor? {
    didSet {
      if kind == 1 && (oldValue == nil) != (authoredTint == nil) { refreshBitmap() }
    }
  }
  private var hasCornerClip = false
  #if COLOUR_SCOPES
    var scopeTint: UIColor? { didSet { applyImageTint() } }
    func clearImageScopeTint() { scopeTint = nil }
    private func applyImageTint() {
      tintColor =
        (kind == 1 || kind == 2 || displayedImage?.renderingMode == .alwaysTemplate
          ? authoredTint : nil)
        ?? scopeTint
    }
  #endif
  deinit {
    let loader = self.loader
    let interest = self.interest
    let assetInterest = self.assetInterest
    guard let loader, interest != nil || assetInterest != nil else { return }
    let cancel = {
      if let (url, ticket) = interest { loader.cancel(url, ticket) }
      if let (key, ticket) = assetInterest { loader.cancelAsset(key, ticket) }
    }
    if Thread.isMainThread { cancel() } else { DispatchQueue.main.async(execute: cancel) }
  }
  var listSymbol = false
  var recycledImage = false
  /// The view goes to another item: it returns to what a newly made view holds, whatever its
  /// previous source, so the entering item asks as a new view asks. The leaving item's request
  /// and natural-size callback are dropped by identity.
  func resetRecycledImage() {
    listSymbol = false
    imageBlur = nil
    preferredSymbolConfiguration = nil
    imageEdges = 0
    recycledImage = true
    frame = .zero
    cancelImage()
    source = ""
    label = nil
    kind = 0
    fit = 0
    loader = nil
    onNatural = nil
    deferredLazyLoad = false
    deferredLazySize = nil
    lazyLoading = false
    decodedOnMain = false
    authoredTint = nil
    tintColor = nil
    clipCorners(from: nil)
    clearImageScopeTint()
    clearLoadFailure()
  }
  func clipCorners(from layer: CALayer?) {
    if let m = layer?.mask as? CAShapeLayer, let p = m.path {
      let c = (self.layer.mask as? CAShapeLayer) ?? CAShapeLayer()
      (c.frame, c.contentsScale, c.path) = (m.frame, m.contentsScale, p)
      if self.layer.mask !== c { self.layer.mask = c }
      if self.layer.cornerRadius != 0 { self.layer.cornerRadius = 0 }
      hasCornerClip = true
    } else if let l = layer, l.cornerRadius > 0 {
      if self.layer.mask != nil { self.layer.mask = nil }
      if self.layer.cornerRadius != l.cornerRadius { self.layer.cornerRadius = l.cornerRadius }
      if self.layer.cornerCurve != l.cornerCurve { self.layer.cornerCurve = l.cornerCurve }
      if self.layer.maskedCorners != l.maskedCorners { self.layer.maskedCorners = l.maskedCorners }
      hasCornerClip = true
    } else if hasCornerClip {
      (hasCornerClip, self.layer.cornerRadius, self.layer.mask) = (false, 0, nil)
    }
    updateMode()
  }
  func cancelImage() {
    cancelImageRequest()
    (deferredLazyLoad, deferredLazySize) = (false, nil)
    symbolFont = nil
    (source, displayedImage, pixels, natural) = ("", nil, .zero, .zero)
  }
  func retireImage(keepingDisplay: Bool) {
    if !keepingDisplay {
      cancelImage()
      return
    }
    cancelImageRequest()
    loader = nil
    onNatural = nil
  }
  private func cancelImageRequest() {
    if !source.isEmpty { notifyImageMountRemoved(cancelled: interest != nil) }
    identity = UUID()
    if let (url, ticket) = interest { loader?.cancel(url, ticket) }
    interest = nil
    if let (key, ticket) = assetInterest { loader?.cancelAsset(key, ticket) }
    assetInterest = nil
  }
  func setImagePriority(_ priority: ImagePriority) {
    loadPriority = priority
    if let (url, ticket) = interest {
      loader?.updatePriority(url, ticket, to: priority)
    } else if deferredLazyLoad && priority != .behind && kind != 2 {
      deferredLazyLoad = false
      let sz = deferredLazySize ?? bounds.size
      deferredLazySize = nil
      requestIfSized(true, in: sz)
    }
  }
  func configure(
    source: String, kind: UInt32, fit: UInt32, tint: UIColor?, label: String,
    loader: ImageLoader, initialSize: CGSize? = nil, lazy: Bool = false,
    symbolFont: UIFont? = nil, onNatural: ((CGSize?) -> Void)? = nil
  ) {
    self.lazyLoading = lazy
    let refit = self.fit != fit
    self.onNatural = onNatural
    self.fit = fit
    if self.label != label {
      self.label = label
      accessibilityLabel = label
      isAccessibilityElement = !label.isEmpty
      accessibilityTraits = .image
    }
    authoredTint = tint
    #if !COLOUR_SCOPES
      let nextTint =
        kind == 1 || kind == 2 || displayedImage?.renderingMode == .alwaysTemplate ? tint : nil
      if tintColor != nextTint { tintColor = nextTint }
    #endif
    let changed = self.kind != kind || !self.source.utf8.elementsEqual(source.utf8)
    let wasRenewed = renewed
    renewed = false
    if changed {
      let previous = displayedImage
      let previousSize = natural
      let retain = !wasRenewed && !source.isEmpty && self.kind != 2 && kind != 2
      cancelImage()
      self.source = source
      self.kind = kind
      self.loader = loader
      if retain {
        displayedImage = previous
        natural = previousSize
      }
      if source.isEmpty { onNatural?(nil) }
    }
    if kind == 2 && (changed || self.symbolFont != symbolFont) {
      self.symbolFont = symbolFont
      let configuration = symbolFont.map { UIImage.SymbolConfiguration(font: $0) }
      func symbol() -> UIImage? { UIImage(systemName: source, withConfiguration: configuration) }
      #if VECTORS
        displayedImage = template(initialSize ?? bounds.size) ?? symbol()
      #else
        displayedImage = symbol()
      #endif
      if displayedImage == nil {
        NSLog(
          "Exact refused image: unknown system symbol %@; choose an installed system symbol",
          source)
      }
      let size = displayedImage?.size ?? .zero
      if !source.isEmpty && (changed || size != natural) {
        natural = size
        onNatural?(displayedImage == nil ? nil : natural)
      }
    }
    #if COLOUR_SCOPES
      applyImageTint()
    #endif
    updateMode()
    if kind != 2 {
      requestIfSized(changed || refit, in: initialSize ?? bounds.size)
    }
  }
  override func layoutSubviews() {
    if backdrop != nil && edgeBinding?.isActive != true { remountEdges() }
    super.layoutSubviews()
    #if VECTORS
      if kind == 2, let resized = template(bounds.size), displayedImage !== resized {
        displayedImage = resized
      }
    #endif
    if kind != 2 { requestIfSized(false, in: bounds.size) }
    updateMode()
  }
  private func updateMode() {
    let mode: UIView.ContentMode
    switch fit {
    // The slot aligns titles. UIKit draws its configured symbol at its own size.
    case 2 where listSymbol && displayedImage?.isSymbolImage == true: mode = .center
    case 2: mode = .scaleAspectFit
    case 3: mode = .scaleAspectFill
    case 4: mode = .center
    case 5:
      mode =
        natural.width <= bounds.width && natural.height <= bounds.height ? .center : .scaleAspectFit
    default: mode = .scaleToFill
    }
    let changed = contentMode != mode
    if changed { contentMode = mode }
    if imageBlur != nil && (changed || bounds.size != lastBlurBounds) { refreshBitmap() }
    if let backdrop, backdrop.1.contentMode != mode { backdrop.1.contentMode = mode }
    let clip = ((fit == 3 || fit == 4) && backdrop == nil) || hasCornerClip
    if clipsToBounds != clip { clipsToBounds = clip }
  }
  private func requestIfSized(_ changed: Bool, in points: CGSize) {
    guard let loader = loader, !source.isEmpty else { return }
    if lazyLoading && loadPriority == .behind && kind == 0 && displayedImage == nil {
      deferredLazyLoad = true
      deferredLazySize = points
      return
    }
    deferredLazyLoad = false
    deferredLazySize = nil
    let scale = window?.screen.scale ?? UIScreen.main.scale
    let size = CGSize(
      width: max(1, ceil((points.width > 0 ? points.width : 512) * scale)),
      height: max(1, ceil((points.height > 0 ? points.height : 512) * scale)))
    guard changed || size != pixels else { return }
    if kind == 0 {
      notifyImageMountRequested(from: pixels, to: size, replacing: interest != nil)
    }
    pixels = size
    identity = UUID()
    let expected = identity
    let finish: (Result<LoadedImage, Error>) -> Void = { [weak self] result in
      guard let self = self, self.identity == expected else {
        return
      }
      self.interest = nil
      self.assetInterest = nil
      switch result {
      case .success(let loaded):
        self.displayedImage = loaded.image
        #if COLOUR_SCOPES
          self.applyImageTint()
        #else
          self.tintColor =
            self.kind == 1 || self.displayedImage?.renderingMode == .alwaysTemplate
            ? self.authoredTint : nil
        #endif
        self.natural = loaded.natural
        self.decodedOnMain = loaded.decodedOnMain
        if self.fit == 5 { self.updateMode() }
        self.onNatural?(loaded.natural)
      case .failure(let error):
        guard (error as? URLError)?.code != .cancelled,
          (error as NSError).code != NSURLErrorCancelled
        else { return }
        self.onNatural?(nil)
        #if DEVELOPMENT
          self.loadFailure = error.localizedDescription
        #endif
        NSLog("Exact refused image: %@; check the source and response", error.localizedDescription)
      }
    }
    if kind == 0, let url = URL(string: source) {
      if let (old, ticket) = interest {
        loader.cancel(old, ticket)
      }
      interest = (
        url,
        loader.load(url, pixels: size, fit: fit, scale: scale, priority: loadPriority, done: finish)
      )
    } else if kind == 1 {
      if let (key, ticket) = assetInterest { loader.cancelAsset(key, ticket) }
      assetInterest = loader.loadAsset(source, pixels: size, priority: loadPriority, done: finish)
    } else if kind == 0 {
      onNatural?(nil)
    }
  }
  #if DEVELOPMENT
    func readback() -> [String: Any] {
      [
        "loadFailure": loadFailure, "source": source, "kind": kind, "fit": fit,
        "natural": [natural.width, natural.height],
        "imageTrait": accessibilityTraits.contains(.image),
        "class": String(describing: type(of: self)),
        "frame": [frame.minX, frame.minY, frame.width, frame.height],
        "mode": contentMode.rawValue, "clips": clipsToBounds, "accessible": isAccessibilityElement,
        "label": accessibilityLabel ?? "", "hasImage": displayedImage != nil,
        "pixelWidth": displayedImage?.cgImage?.width ?? 0,
        "pixelHeight": displayedImage?.cgImage?.height ?? 0,
        "decodeMain": decodedOnMain, "renderingMode": displayedImage?.renderingMode.rawValue ?? -1,
        "tintRed": tintColor == .red,
      ]
    }
  #endif
}

@MainActor @inline(__always)
func mountImageEdges<T: UIView>(_: T, _: UInt32) -> (UIView, UIImageView)? { nil }

@MainActor func resolvedSceneImage(_ view: UIImageView) -> UIImage? {
  (view as? SceneImageView)?.displayedImage ?? view.image
}
