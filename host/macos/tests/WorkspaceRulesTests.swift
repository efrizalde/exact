import Foundation

@main
struct WorkspaceRulesTests {
  static func main() throws {
    for size in [100, 800] { checkProjection(size) }
    checkMenuInheritance()
    let limits: [ClosedRange<CGFloat>] = [128...420, 160...520]
    var layout = MacWorkspaceLayout()
    layout.widths = ["source": 380, "items": 430]
    layout.table = true
    let key = "exact.tests.workspace.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: key)!
    defer { defaults.removePersistentDomain(forName: key) }
    layout.persist(to: defaults)
    let restored = MacWorkspaceLayout.load(from: defaults)
    precondition(restored.table)
    func widths(_ width: CGFloat) -> [CGFloat] {
      restored.fitted(
        names: ["source", "items"], defaults: [216, 280], limits: limits, total: width)
    }
    precondition(widths(1340) == [380, 430])
    precondition(widths(1000) == [380, 200])
    precondition(widths(780) == [200, 160])
    precondition(widths(450) == [128, 160])
    precondition(widths(1340) == [380, 430], "window shrink changed preference")
    precondition(
      restored.fitted(
        names: ["foreign", "source"], defaults: [216, 280],
        limits: limits, total: 1160) == [216, 380])
    layout.widths = ["source": -10, "items": 4000]
    precondition(
      layout.fitted(
        names: ["source", "items"], defaults: [216, 280], limits: limits,
        total: 1160) == [128, 520])
    defaults.set(Data([0xff]), forKey: MacWorkspaceLayout.key)
    precondition(MacWorkspaceLayout.load(from: defaults).widths.isEmpty)
    var discarded: [Int] = []
    precondition(
      !MacReview.confirm(
        [1, 2], allows: { $0 == 1 },
        discard: {
          discarded.append($0)
          return true
        }))
    precondition(discarded.isEmpty)
    precondition(
      !MacReview.confirm(
        [1, 2], allows: { _ in true },
        discard: {
          discarded.append($0)
          return false
        }))
    precondition(discarded == [1])

    let document = "كلمات\r\n📄\n"
    precondition(tryPlain(Data(document.utf8)) == document)
    precondition(tryPlain(Data([0x80])) == nil)
    precondition(tryPlain(Data([65, 0, 66])) == nil)

    let draft = "🗒️ draft"
    let afterIcon = "🗒️".utf16.count
    precondition(MacDrop.inserting("/notes", into: draft, at: afterIcon) == "🗒️/notes draft")
    precondition(MacDrop.inserting("first ", into: draft, at: 0) == "first " + draft)
    precondition(MacDrop.inserting("!", into: draft, at: draft.utf16.count) == draft + "!")
    precondition(MacDrop.inserting("x", into: draft, at: 1) == nil)
    precondition(MacDrop.inserting("x", into: draft, at: 2) == nil)
    precondition(MacDrop.inserting("x", into: draft, at: -1) == nil)
    precondition(MacDrop.inserting("x", into: draft, at: NSNotFound) == nil)

    var deliveries = 0
    for editable in [true, false] {
      for accepted in [true, false] {
        let previous = deliveries
        let result = MacDrop.commit(editable ? 27 : nil, text: "file") { target, body in
          precondition(target == 27 && body == "file")
          deliveries += 1
          return accepted
        }
        precondition(result == (editable && accepted))
        precondition(deliveries == previous + (editable ? 1 : 0))
      }
    }
    precondition(!MacDrop.commit(3, text: "") { _, _ in preconditionFailure() })
    precondition(
      MacPaneResize.width(proposal: 550, total: 1000, other: 280, min: 128, max: 420) == 300)
    precondition(
      MacPaneResize.width(proposal: -1, total: 1160, other: 280, min: 128, max: 420) == 128)
    precondition(
      MacPaneResize.width(proposal: 550, total: 1160, other: 280, min: 128, max: 420) == 420)
  }

  // Non-owner rows can be numerous. Only the affected owners should be read.
  static func checkProjection(_ size: Int) {
    var projection = MacProjectionIndex<String>()
    var commands: [UInt32: String] = [2: "Save", 4: "Save As"]
    let others = (0..<size).map { UInt32($0 + 1000) }
    var siblings: [UInt32] = [3] + others + [1]
    var branch3: [UInt32] = [5, 4]
    var reads: [UInt32] = []
    var orderReads = 0
    var hidden = false
    func apply(
      whole: Bool = false, candidates: Set<UInt32> = [], changed: Set<UInt32> = [],
      removed: [UInt32] = [], reordered: Bool = false, roots: [UInt32] = [0],
      inherits: Bool = true
    ) -> Bool {
      reads.removeAll()
      orderReads = 0
      let packedRoots = roots + [9999]
      return projection.update(
        whole: whole, candidates: candidates, changed: changed,
        removed: removed, reordered: reordered, refreshAll: false,
        roots: packedRoots.prefix(roots.count), inherits: inherits,
        parent: { id in roots.contains(id) ? -1 : ([1: 0, 2: 1, 3: 0, 4: 3, 5: 3][id] ?? -1) },
        children: { id in
          orderReads += 1
          switch id {
          case 0: return siblings
          case 1: return [2]
          case 3: return branch3
          default: preconditionFailure("walked unrelated descendants")
          }
        },
        read: { id in
          reads.append(id)
          return commands[id].map { hidden ? "disabled " + $0 : $0 }
        })
    }
    precondition(apply(whole: true, candidates: [2, 4]))
    precondition(projection.values == ["Save As", "Save"])
    for id in others {
      precondition(!apply(changed: [id]))
      precondition(reads.isEmpty && orderReads == 0, "unrelated text scanned commands")
    }
    commands[2] = "Save All"
    precondition(apply(candidates: [2], changed: [2]))
    precondition(reads == [2] && orderReads == 0, "single command decoded its siblings")
    precondition(!apply(changed: [0], inherits: false))
    precondition(reads.isEmpty && orderReads == 0, "key listeners reread on an ancestor edit")
    precondition(!apply(changed: [1, 3, others[0]], reordered: true, inherits: false))
    precondition(reads.isEmpty && orderReads == 0, "non-fork reorder rebuilt projection")
    siblings.reverse()
    precondition(apply(changed: [0], reordered: true, inherits: false))
    precondition(reads.isEmpty && projection.order == [2, 4], "key listener order")
    precondition(projection.values == ["Save All", "Save As"])
    hidden = true
    precondition(apply(changed: [0]))
    precondition(projection.values == ["disabled Save All", "disabled Save As"])
    commands[5] = "New"
    precondition(apply(candidates: [5]))
    precondition(projection.values == ["disabled Save All", "disabled New", "disabled Save As"])
    branch3.reverse()
    precondition(apply(changed: [3], reordered: true, inherits: false))
    precondition(projection.order == [2, 4, 5], "fork reorder must update listener order")
    branch3.reverse()
    precondition(apply(changed: [3], reordered: true, inherits: false))
    precondition(projection.order == [2, 5, 4], "fork reorder back must restore order")
    commands[2] = nil
    precondition(apply(candidates: [2]))
    precondition(projection.values == ["disabled New", "disabled Save As"])
    hidden = false
    precondition(apply(changed: [0]))
    precondition(projection.values == ["New", "Save As"])
    commands.removeAll()
    precondition(apply(removed: [4, 5]) && projection.values.isEmpty, "retained stale last owner")
    precondition(!apply(changed: [0]))
    commands[1] = "one"
    commands[3] = "two"
    precondition(apply(whole: true, candidates: [1, 3], roots: [3, 1]))
    precondition(projection.values == ["two", "one"])
    precondition(apply(roots: [1, 3]) && projection.values == ["one", "two"])
    precondition(apply(whole: true) && projection.values.isEmpty)
  }

  static func checkMenuInheritance() {
    var commands = MacProjectionIndex<String>(inheritedChangesIncluded: true)
    var parent: Int64 = 1
    var blocked = false
    var reads = 0
    func apply(_ changed: Set<UInt32>, whole: Bool = false, refresh: Bool = false) -> Bool {
      commands.update(
        whole: whole, candidates: whole ? [4] : [], changed: changed, removed: [],
        reordered: false, refreshAll: refresh, roots: parent < 0 ? [0, 3] : [0],
        parent: { id in
          switch id {
          case 0: return -1
          case 3: return parent
          case 4: return 3
          default: return 0
          }
        },
        children: { _ in preconditionFailure("only one command path") },
        read: { id in
          precondition(id == 4)
          reads += 1
          return blocked ? "blocked" : "enabled"
        })
    }
    precondition(apply([], whole: true))
    precondition(!apply([1]) && reads == 1)
    // A retained branch moves under an inert container without changing the button.
    parent = 2
    blocked = true
    precondition(apply([3]) && commands.values == ["blocked"])
    // Promotion to a root only changes the old parent's child list.
    parent = -1
    blocked = false
    precondition(apply([2]) && commands.values == ["enabled"])
    blocked = true
    precondition(apply([], refresh: true) && commands.values == ["blocked"])
  }

  static func tryPlain(_ data: Data) -> String? {
    try? MacTextFile.read(data)
  }
}
