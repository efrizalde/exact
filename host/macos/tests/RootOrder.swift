final class SceneBoxView: NSView { var nodeId: UInt32 = 0 }
func macScrollDocumentNode(_ view: NSView) -> UInt32? { nil }
func macGlassOwner(_ view: NSView) -> UInt32? { nil }

struct Revision {
  struct Header { var roots = 2 }
  var header = Header()
  var children: [UInt32] = [1, 2, 3, 4]
}

final class Snapshot {
  var visited: [UInt32] = []
  var rows: [UInt32] = []
  var all: [UInt32] { preconditionFailure("root reorder walked the whole scene") }
  func children(_ id: UInt32) -> [UInt32] {
    visited.append(id)
    switch id {
    case 1: return [3, 4]
    case 2: return rows
    case 4: return [5, 6]
    default: preconditionFailure("walked below a mounted view")
    }
  }
}

extension SessionView {
  func checkOrder(_ count: UInt32) {
    let snapshot = Snapshot()
    let sheet = NSView()
    for id: UInt32 in [2, 3, 5, 6] {
      let view = SceneBoxView()
      view.nodeId = id
      views[id] = view
      (id == 5 ? sheet : self).addSubview(view)
    }
    let list = views[2]!
    snapshot.rows = Array(100..<(100 + count))
    for id in snapshot.rows {
      let row = NSView()
      list.addSubview(row)
      views[id] = row
    }
    var revision = Revision()
    for expected: [UInt32] in [[3, 6, 2], [2, 3, 6]] {
      snapshot.visited = []
      let children = orderedDirectChildren(of: self, in: snapshot, revision: revision)
      precondition(children.map { $0.0 } == expected && snapshot.visited == [1, 4])
      revision.children.swapAt(0, 1)
    }
    snapshot.visited = []
    let children = orderedDirectChildren(of: list, in: snapshot, revision: revision)
    precondition(children.map { $0.0 } == snapshot.rows && snapshot.visited == [2])
  }
}

MainActor.assumeIsolated {
  _ = NSApplication.shared
  for count: UInt32 in [100, 800] { SessionView().checkOrder(count) }
}
