// The app supplies content and actions. The effect is a backdrop and never owns a hit.
private enum MacMaterial {
  case blur(NSVisualEffectView.Material)
  case glass(clear: Bool, prominent: Bool)
}

// AppKit can clear the whole visible rect behind a glass effect during
// cacheDisplay. Bound just its decoration while copying the window.
@MainActor struct MacMaterialCapture {
  private var changed: [NSView] = []

  mutating func prepare(_ view: NSView) {
    guard view is MacMaterialView, !view.clipsToBounds else { return }
    changed.append(view)
    view.clipsToBounds = true
  }

  func restore() {
    for view in changed { view.clipsToBounds = false }
  }
}

private final class MacMaterialView: NSView {
  var behindField = false
  fileprivate private(set) var effect: NSView?
  private var tint: (UInt32, UInt32)?
  private var accent = false

  override func hitTest(_ point: NSPoint) -> NSView? { nil }

  private func use<T: NSView>(_ type: T.Type, make: () -> T) -> T {
    if let current = effect as? T { return current }
    effect?.removeFromSuperview()
    let next = make()
    next.autoresizingMask = [.width, .height]
    next.setAccessibilityElement(false)
    addSubview(next)
    effect = next
    return next
  }

  func configure(_ material: MacMaterial, row: ExactSceneMaterial, radius: CGFloat, active: Bool) {
    switch material {
    case .glass(let clear, let prominent):
      if #available(macOS 26.0, *) {
        let glass = use(NSGlassEffectView.self) { NSGlassEffectView(frame: bounds) }
        let style: NSGlassEffectView.Style = clear ? .clear : .regular
        if glass.style != style { glass.style = style }
        if glass.cornerRadius != radius { glass.cornerRadius = radius }
        tint = row.tinted != 0 ? (row.tint_light, row.tint_dark) : nil
        accent = prominent
        #if compiler(>=6.4)
          if #available(macOS 27.0, *) {
            let interactive = row.interactive == 2 || (row.interactive == 0 && active)
            if glass.effectIsInteractive != interactive { glass.effectIsInteractive = interactive }
          }
        #endif
        updateTint()
      } else {
        blur(clear ? .underWindowBackground : .popover, radius)
      }
    case .blur(let style):
      blur(style, radius)
    }
  }

  private func blur(_ style: NSVisualEffectView.Material, _ radius: CGFloat) {
    let blur = use(NSVisualEffectView.self) {
      let view = NSVisualEffectView(frame: bounds)
      view.blendingMode = .withinWindow
      view.state = .followsWindowActiveState
      view.wantsLayer = true
      return view
    }
    if blur.material != style { blur.material = style }
    if let layer = blur.layer, layer.cornerRadius != radius {
      layer.cornerRadius = radius
      layer.cornerCurve = .continuous
      layer.masksToBounds = radius > 0
    }
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    updateTint()
  }

  func updateTint() {
    if #available(macOS 26.0, *), let glass = effect as? NSGlassEffectView {
      let color =
        tint.map { packedNSColor(macViewIsDark(self) ? $0.1 : $0.0) }
        ?? (accent ? NSColor.controlAccentColor : nil)
      if glass.tintColor != color { glass.tintColor = color }
    }
  }
}

// AppKit merges only descendants of the container's contentView. Keep the
// same flipped coordinates as the scene, including when a toolbar wraps.
private final class MacGlassContent: NSView {
  weak var owner: SceneBoxView?
  override var isFlipped: Bool { true }
}

func macGlassContent(_ view: NSView) -> NSView? {
  if #available(macOS 26.0, *), view is SceneBoxView,
    let group = view.subviews.first as? NSGlassEffectContainerView
  {
    return group.contentView
  }
  return nil
}

func macGlassOwner(_ view: NSView) -> UInt32? {
  (view as? MacGlassContent)?.owner?.nodeId
}

func isAppBackdropSubview(_ view: NSView) -> Bool {
  if #available(macOS 26.0, *), view is NSGlassEffectContainerView { return true }
  return (view as? MacMaterialView)?.behindField == false
}

// Reopening a panel usually creates new scene IDs. Keep only the two
// decorative glass styles. Group containers own content and cannot be reused.
struct MacGlassBackdrops {
  fileprivate var regular: MacMaterialView?
  fileprivate var clear: MacMaterialView?
  fileprivate weak var deferredDialog: SceneBoxView?

  fileprivate mutating func take(_ material: MacMaterial) -> MacMaterialView? {
    guard case .glass(let transparent, _) = material else { return nil }
    if transparent {
      defer { clear = nil }
      return clear
    }
    defer { regular = nil }
    return regular
  }
}

extension SessionView {
  // A show command can arrive before the window goes idle, without a new scene.
  func prepareDialogGlass(_ opening: UInt32? = nil) {
    guard let box = glassBackdrops.deferredDialog, opening == nil || opening == box.nodeId else {
      return
    }
    glassBackdrops.deferredDialog = nil
    let id = box.nodeId
    guard views[id] === box, let snapshot, opening != nil || isClosedAppDialog(self, id, snapshot)
    else { return }
    applyAppMaterialOnBox(box, id, snapshot, self, closed: false)
  }
}

@MainActor func removeAppMaterialFromBox(_ box: SceneBoxView, savingFor host: SessionView? = nil) {
  guard let backdrop = box.subviews.first, isAppBackdropSubview(backdrop) else { return }
  backdrop.removeFromSuperview()
  guard #available(macOS 26.0, *), let host, let background = backdrop as? MacMaterialView,
    let glass = background.effect as? NSGlassEffectView
  else { return }
  if glass.style == .clear {
    host.glassBackdrops.clear = background
  } else {
    host.glassBackdrops.regular = background
  }
}

func macHasMaterial(_ snapshot: Snapshot, _ id: UInt32) -> Bool {
  let row: ExactSceneMaterial? = snapshot.row(id, .material)
  return row != nil
}

@MainActor func applyAppMaterialOnBox(
  _ box: SceneBoxView, _ id: UInt32, _ snapshot: Snapshot, _ host: SessionView, closed: Bool
) {
  guard let row: ExactSceneMaterial = snapshot.row(id, .material) else {
    removeAppMaterialFromBox(box, savingFor: host)
    return
  }
  // Keep AppKit from fitting the scene box to the effect's intrinsic size.
  if !box.translatesAutoresizingMaskIntoConstraints {
    box.translatesAutoresizingMaskIntoConstraints = true
  }
  if #available(macOS 26.0, *), row.group != 0 {
    let group: NSGlassEffectContainerView
    if let mounted = box.subviews.first as? NSGlassEffectContainerView {
      group = mounted
    } else {
      removeAppMaterialFromBox(box)
      group = NSGlassEffectContainerView(frame: box.bounds)
      group.autoresizingMask = [.width, .height]
      let content = MacGlassContent(frame: box.bounds)
      content.owner = box
      content.autoresizingMask = [.width, .height]
      group.contentView = content
      box.addSubview(group, positioned: .below, relativeTo: box.subviews.first)
    }
    group.spacing = CGFloat(row.group_spacing)
    return
  }
  guard let material = macBackdrop(row) else {
    removeAppMaterialFromBox(box, savingFor: host)
    return
  }
  // Only the first closed glass dialog can use the editor's existing idle turn.
  if #available(macOS 26.0, *), closed, AppEditorIdle.enabled, case .glass = material {
    if host.firstFrameTime == nil && host.glassBackdrops.deferredDialog == nil {
      host.glassBackdrops.deferredDialog = box
    }
    if host.glassBackdrops.deferredDialog === box,
      box.subviews.first.map(isAppBackdropSubview) != true
    {
      return
    }
  }
  let background: MacMaterialView
  if let mounted = box.subviews.first as? MacMaterialView, !mounted.behindField {
    background = mounted
  } else {
    removeAppMaterialFromBox(box)
    if let reused = host.glassBackdrops.take(material) {
      background = reused
      background.frame = box.bounds
    } else {
      background = MacMaterialView(frame: box.bounds)
      background.autoresizingMask = [.width, .height]
    }
    box.addSubview(background, positioned: .below, relativeTo: box.subviews.first)
  }
  let radius = CGFloat(box.paint?.top_left_x ?? (row.button_style == 0 ? 0 : 8))
  background.configure(
    material, row: row, radius: radius, active: box.isPressable && !box.isDisabled)
}

func refreshAppMaterialAppearance(_ box: SceneBoxView, _ ap: NSAppearance?) {
  if let background = box.subviews.first as? MacMaterialView, !background.behindField {
    background.updateTint()
  }
}
