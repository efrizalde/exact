import UIKit

final class ScopedPaintLayer: CALayer {
  weak var traitOwner: UIView?
  var paintedScheme: UIUserInterfaceStyle?
}

func resetPooledLayerScope(_ layer: CALayer) {
  if let scoped = layer as? ScopedPaintLayer {
    scoped.traitOwner = nil
    scoped.paintedScheme = nil
  }
}

extension SceneBox {
  // A sheet can finish applying its appearance after its controller repaints.
  func refreshScopedPaint(after previous: UITraitCollection?) {
    let scheme = traitCollection.userInterfaceStyle
    let id = UInt32(truncatingIfNeeded: tag)
    guard previous?.userInterfaceStyle != scheme, let host,
      let layer = host.layers[id] as? ScopedPaintLayer, layer.traitOwner === self
    else { return }
    host.refreshScopedPaint(id, layer, for: self)
  }
}

extension SessionView {
  // UIKit can deliver the owner's new traits before or after the scope walk.
  func refreshScopedPaint(_ id: UInt32, _ layer: ScopedPaintLayer, for owner: UIView) {
    guard layer.paintedScheme != owner.traitCollection.userInterfaceStyle else { return }
    worked("scope-paint", id)
    style(id)
  }

  func resetRecycledColourScope(_ id: UInt32, _ view: UIView) {
    guard installedColourScopes.remove(id) != nil else { return }
    view.overrideUserInterfaceStyle = .unspecified
    view.tintColor = nil
  }

  func needsColourScopes(_ revision: Revision) -> Bool {
    // A publication omitting the last scope still has an installed override to clear.
    return !revision.scopes.isEmpty || !installedColourScopes.isEmpty
  }

  func presentColourScopes(_ revision: Revision, mounted: [UInt32]) {
    guard let snapshot else { return }
    func accent(_ scope: ExactSceneColourScope?) -> UIColor? {
      let tint: UIColor?
      switch SceneScopeAccent(rawValue: scope?.accent ?? 0)! {
      case .inherit: tint = nil
      case .auto:
        tint = UIColor { [weak self] traits in
          (self?.window?.tintColor ?? .systemBlue).resolvedColor(with: traits)
        }
      case .rgba: tint = packedControlColour(scope!.light, scope!.dark)
      }
      return tint
    }
    var removed = Set(
      revision.removals.filter { $0.table == SceneTable.colourscope.rawValue }
        .map { UInt32(truncatingIfNeeded: $0.key) })
    let authored = Set(revision.scopes.map { $0.node })
    if revision.header.whole != 0 {
      removed.formUnion(installedColourScopes.subtracting(authored))
    }
    installedColourScopes.subtract(removed)
    installedColourScopes.subtract(
      revision.removals.lazy.filter { $0.table == SceneTable.node.rawValue }
        .map { UInt32(truncatingIfNeeded: $0.key) })
    installedColourScopes.formUnion(authored)
    var appearanceChanges = mounted
    // A scope-only delta probes each changed scope row once. An affected scheme can
    // visit each member of its subtree once, and each visited member can repaint once.
    let ids = authored.union(removed).union(mounted)
    for id in ids {
      worked("scope-read", id)
      let scope: ExactSceneColourScope? = snapshot.row(id, .colourscope)
      guard scope != nil || removed.contains(id) else { continue }
      worked("colour-scope", id)
      guard let view = views[id] else {
        // A removed row can take its wrapper view away before descendants repaint.
        if removed.contains(id) {
          appearanceChanges.append(id)
        }
        continue
      }
      let style: UIUserInterfaceStyle
      switch SceneScopeScheme(rawValue: scope?.scheme ?? 0)! {
      case .inherit: style = .unspecified
      case .light: style = .light
      case .dark: style = .dark
      }
      if view.overrideUserInterfaceStyle != style {
        view.overrideUserInterfaceStyle = style
        if #available(iOS 17, *) { view.updateTraitsIfNeeded() }
        appearanceChanges.append(id)
      }
      let tint = accent(scope)
      #if IMAGES
        if let image = view as? SceneImageView {
          image.scopeTint = tint
          continue
        }
      #endif
      view.tintColor = tint
    }
    // A navigation controller can mount a route outside its logical ancestors.
    // Bridge the nearest accent once at that boundary. UIKit handles descendants.
    if !ids.isEmpty {
      for entry in entryByNode.values {
        var changed = ids.contains(entry.node)
        var parent = snapshot.parent(entry.node)
        var inherited: ExactSceneColourScope?
        while let id = UInt32(exactly: parent) {
          changed = changed || ids.contains(id)
          if installedColourScopes.contains(id),
            let scope: ExactSceneColourScope = snapshot.row(id, .colourscope),
            SceneScopeAccent(rawValue: scope.accent) != .inherit
          {
            inherited = scope
            break
          }
          parent = snapshot.parent(id)
        }
        if changed { routeScopeRoot(self, entry.visit)?.tintColor = accent(inherited) }
      }
    }
    // UIKit resolves dynamic colours on views. A CALayer stores resolved CGColors.
    for id in snapshot.subtree(appearanceChanges) {
      worked("scope-visit", id)
      guard let layer = layers[id] as? ScopedPaintLayer else { continue }
      let owner = views[id] ?? placement(id)?.0 ?? self
      if #available(iOS 17, *) { owner.updateTraitsIfNeeded() }
      refreshScopedPaint(id, layer, for: owner)
    }
  }
}
