import UIKit

extension SessionView {
  func updateDocumentTitle(contextChanged: Bool, revision: Revision) {
    let metadataChanged = revision.removals.contains { removal in
      [SceneTable.node, .entry, .documenttitle].contains { $0.rawValue == removal.table }
    }
    if contextChanged || !revision.entries.isEmpty || !revision.titles.isEmpty || metadataChanged {
      #if NAVIGATION
        if let snapshot, !controllers.isEmpty {
          exact_snapshot_visit_titles(snapshot.raw, Unmanaged.passUnretained(self).toOpaque()) {
            context, visit, bytes, count in
            let host = Unmanaged<SessionView>.fromOpaque(context!).takeUnretainedValue()
            guard let item = host.controllers[visit]?.navigationItem else { return }
            let title = bytes.map {
              String(decoding: UnsafeBufferPointer(start: $0, count: count), as: UTF8.self)
            }
            guard item.backButtonTitle != title else { return }
            // An explicit back title otherwise expands the chevron into a text button.
            item.backButtonDisplayMode = title == nil ? .default : .minimal
            item.backButtonTitle = title
          }
        }
      #endif
      presentDocumentTitle()
    }
  }

  func presentDocumentTitle() {
    guard let snapshot, let scene = window?.windowScene,
      let screen = window?.rootViewController as? ScreenController,
      screen.sessions.first === self
    else { return }
    var count = 0
    let title = exact_snapshot_title(snapshot.raw, &count).map {
      String(decoding: UnsafeBufferPointer(start: $0, count: count), as: UTF8.self)
    }
    // https://developer.apple.com/documentation/uikit/uiscene/title
    if scene.title != title { scene.title = title }
  }
}
