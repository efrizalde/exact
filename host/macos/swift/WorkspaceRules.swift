import Foundation

enum MacDrop {
  static func inserting(_ payload: String, into draft: String, at index: Int) -> String? {
    guard index >= 0, index <= draft.utf16.count else { return nil }
    let offset = draft.utf16.index(draft.utf16.startIndex, offsetBy: index)
    guard let position = String.Index(offset, within: draft) else { return nil }
    var result = draft
    result.insert(contentsOf: payload, at: position)
    return result
  }

  static func commit<T>(_ target: T?, text: String?, deliver: (T, String) -> Bool) -> Bool {
    guard let target, let text, !text.isEmpty else { return false }
    return deliver(target, text)
  }
}

enum MacPaneResize {
  static let editorMinimum: CGFloat = 420
  // Reserve space for the editor, including after a window shrink.
  static func width(proposal: CGFloat, total: CGFloat, other: CGFloat, min: CGFloat, max: CGFloat)
    -> CGFloat
  {
    Swift.max(min, Swift.min(proposal.rounded(), max, total - other - editorMinimum))
  }
}

enum MacTextFile {
  static func read(_ data: Data) throws -> String {
    guard !data.contains(0), let text = String(data: data, encoding: .utf8) else {
      throw CocoaError(.fileReadInapplicableStringEncoding)
    }
    return text
  }
}

/// User choices are independent of a temporarily smaller window or a different screen.
struct MacWorkspaceLayout: Codable {
  static let key = "ExactWorkspace.Layout.1"
  var widths: [String: CGFloat] = [:]
  var table = false

  static func load(from defaults: UserDefaults?) -> Self {
    guard let data = defaults?.data(forKey: key),
      let layout = try? JSONDecoder().decode(Self.self, from: data)
    else { return Self() }
    return layout
  }

  func persist(to defaults: UserDefaults?) {
    guard let defaults, let data = try? JSONEncoder().encode(self) else { return }
    defaults.set(data, forKey: Self.key)
  }

  func fitted(names: [String], defaults: [CGFloat], limits: [ClosedRange<CGFloat>], total: CGFloat)
    -> [CGFloat]
  {
    var result = names.indices.map { index in
      let value = widths[names[index]] ?? defaults[index]
      return min(limits[index].upperBound, max(limits[index].lowerBound, value.rounded()))
    }
    var deficit = result.reduce(MacPaneResize.editorMinimum, +) - total.rounded(.down)
    for index in result.indices.reversed() where deficit > 0 {
      let shrink = min(deficit, result[index] - limits[index].lowerBound)
      result[index] -= shrink
      deficit -= shrink
    }
    return result
  }
}

enum MacReview {
  static func confirm<T>(_ editors: [T], allows: (T) -> Bool, discard: (T) -> Bool) -> Bool {
    editors.allSatisfy(allows) && editors.allSatisfy(discard)
  }
}

/// Command and key listener records are sparse. Only owners and the paths joining them to the
/// scene roots are retained. Changing a label does not read the owner's siblings.
struct MacProjectionIndex<Value: Equatable> {
  private var records: [UInt32: Value] = [:]
  private(set) var order: [UInt32] = []
  private var roots: [UInt32] = []
  private var parents: [UInt32: Int64] = [:]
  private var branches: Set<UInt32> = []
  private var forks: Set<UInt32> = []
  private let inheritedChangesIncluded: Bool

  init(inheritedChangesIncluded: Bool = false) {
    self.inheritedChangesIncluded = inheritedChangesIncluded
  }

  var values: [Value] { order.compactMap { records[$0] } }

  mutating func update<Roots: RandomAccessCollection>(
    whole: Bool, candidates: Set<UInt32>, changed: Set<UInt32>, removed: [UInt32],
    reordered: Bool, refreshAll: Bool, roots: Roots, inherits: Bool = true,
    parent: (UInt32) -> Int64, children: (UInt32) -> [UInt32], read: (UInt32) -> Value?
  ) -> Bool where Roots.Element == UInt32 {
    let moved =
      !self.roots.elementsEqual(roots)
      || (parents.count <= changed.count
        ? parents.contains { changed.contains($0.key) && parent($0.key) != $0.value }
        : changed.contains { id in parents[id].map { parent(id) != $0 } ?? false })
    var structural =
      whole || moved || (reordered && !forks.isEmpty && !changed.isDisjoint(with: forks))
    var dirty = candidates
    var updated = false
    if whole {
      updated = !records.isEmpty
      records.removeAll(keepingCapacity: true)
    } else {
      for id in removed where records.removeValue(forKey: id) != nil {
        structural = true
        updated = true
      }
      if refreshAll
        || (inherits
          && (moved || (!inheritedChangesIncluded && !changed.isDisjoint(with: branches))))
      {
        dirty.formUnion(records.keys)
      } else if records.count <= changed.count {
        for id in records.keys where changed.contains(id) { dirty.insert(id) }
      } else {
        for id in changed where records[id] != nil { dirty.insert(id) }
      }
    }
    for id in dirty {
      let previous = records[id]
      let next = read(id)
      guard previous != next else { continue }
      if previous == nil || next == nil { structural = true }
      records[id] = next
      updated = true
    }
    guard structural else { return updated }
    self.roots = Array(roots)
    parents.removeAll(keepingCapacity: true)
    var paths: [UInt32: Set<UInt32>] = [:]
    for owner in records.keys {
      var id = owner
      while parents[id] == nil {
        let up = parent(id)
        parents[id] = up
        guard up >= 0 else { break }
        paths[UInt32(up), default: []].insert(id)
        id = UInt32(up)
      }
    }
    branches = Set(paths.keys)
    forks = Set(paths.compactMap { $0.value.count > 1 ? $0.key : nil })
    var next: [UInt32] = []
    var stack = Array(roots.reversed())
    while let id = stack.popLast() {
      if records[id] != nil { next.append(id) }
      guard let below = paths[id] else { continue }
      if below.count == 1, let child = below.first {
        stack.append(child)
      } else {
        for child in children(id).reversed() where below.contains(child) { stack.append(child) }
      }
    }
    guard order != next else { return updated }
    order = next
    return true
  }
}
