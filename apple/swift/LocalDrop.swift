import Foundation

extension LocalLinkTransfer {
  // Bind only the synchronous native hit test. A plain receiver still passes
  // ordinary taps and clicks through to views below it.
  static let hitOwner = TaskLocal<ObjectIdentifier?>(wrappedValue: nil)

  static func takesHit(_ host: SessionView, _ id: UInt32) -> Bool {
    hitOwner.get() == ObjectIdentifier(host)
      && host.snapshot?.row(id, .droptarget) as ExactSceneDropTarget? != nil
  }

  // A preview reads only the app-local item. The engine checks the live exclusion
  // list again when it consumes the drop, even if the scene has not caught up.
  func accepted(by id: UInt32, in scene: Snapshot) -> Bool {
    guard let row: ExactSceneDropTarget = scene.row(id, .droptarget),
      let node = scene.node(id), node.flags & SceneFlag.disabled == 0, !scene.inert(id)
    else { return false }
    let effect: ExactSceneEffect? = scene.row(id, .effect)
    guard effect?.interactive != 0 else { return false }
    if row.type_end == 0 { return true }
    var count = 0
    guard
      let start = exact_snapshot_side_text(
        scene.raw, SceneTable.droptarget.rawValue, UInt64(id), &count)
    else { return false }
    let bytes = UnsafeBufferPointer(start: start, count: count)
    let end = Int(row.type_end)
    guard end <= count, type.utf8.elementsEqual(bytes[..<end]) else { return false }
    if end == count { return true }
    let allowed = CharacterSet(
      charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.!~*'()")
    guard let encoded = data.addingPercentEncoding(withAllowedCharacters: allowed) else {
      return false
    }
    var begin = end
    for i in end..<count where bytes[i] == 10 {
      if bytes[begin..<i].elementsEqual(encoded.utf8) { return false }
      begin = i + 1
    }
    return begin == count
  }

  func dropValue(client: CGPoint, offset: CGPoint) -> String {
    "\(type)\n\(client.x)\n\(client.y)\n\(offset.x)\n\(offset.y)\n\(data)"
  }
}

// Build one chain from the current native hit. Observers on either side of
// the closest declared destination can aim a gap but cannot take its drop.
struct DropPath {
  struct Visit {
    let row: ExactSceneDropTarget
    let generation: UInt32
    let client: CGPoint
    let offset: CGPoint
    var sentOver = false

    func matches(_ other: Visit) -> Bool {
      row.node == other.row.node && generation == other.generation
    }
  }

  // A blank hit in a new sheet supersedes the previous preview. A callback
  // from a covered root can only dismiss its own preview.
  var hitRoot = false
  private(set) var hasReceiver = false
  private(set) var receiver: Visit?
  private(set) var listeners: [Visit] = []

  mutating func include(
    _ id: UInt32, _ scene: Snapshot, _ item: LocalLinkTransfer,
    client: CGPoint, offset: CGPoint, inside: Bool
  ) {
    guard let row: ExactSceneDropTarget = scene.row(id, .droptarget),
      let generation = scene.node(id)?.generation
    else { return }
    if row.type_end != 0 {
      if hasReceiver { return }
      hasReceiver = true
    }
    // A child may overflow an unclipped receiver. Its ancestor still
    // owns the decision even when the point lies outside its bounds.
    guard inside, item.accepted(by: id, in: scene) else { return }
    let visit = Visit(row: row, generation: generation, client: client, offset: offset)
    if row.type_end != 0 { receiver = visit }
    if row.drag_enter != 0 || row.drag_over != 0 || row.drag_leave != 0 {
      listeners.append(visit)
    }
  }
}

@MainActor
final class LinkPreview: LocalPreview {
  weak var host: SessionView?
  weak var item: LocalLinkTransfer?
  weak var root: AnyObject?
  let header: ExactSceneHeader
  var listeners: [DropPath.Visit] = []
  private var transition: UInt64 = 0

  init(_ host: SessionView, _ item: LocalLinkTransfer, _ scene: Snapshot) {
    self.host = host
    self.item = item
    header = scene.header
  }

  func owns(_ host: SessionView, _ scene: Snapshot) -> Bool {
    self.host === host && header.session == scene.header.session
      && header.generation == scene.header.generation
  }

  func post(_ visit: DropPath.Visit, _ kind: SceneNativeEvent) {
    guard let item, let host, let scene = host.snapshot, owns(host, scene),
      scene.node(visit.row.node)?.generation == visit.generation
    else { return }
    let wire = item.dropValue(client: visit.client, offset: visit.offset)
    _ = host.postLocalDrag(visit.row.node, kind, wire, scene)
  }

  func update(_ next: [DropPath.Visit]) {
    update(next, send: post)
  }

  func update(_ next: [DropPath.Visit], send: (DropPath.Visit, SceneNativeEvent) -> Void) {
    // Sending an action can synchronously move the hit. Only visits already
    // reached need a leave, and the newest transition owns the remaining work.
    transition &+= 1
    let turn = transition
    if listeners.count == next.count
      && zip(listeners, next).allSatisfy({ old, new in
        old.matches(new) && old.client == new.client && old.offset == new.offset
          && (new.row.drag_over == 0 || old.sentOver)
      })
    {
      return
    }
    for old in listeners where !next.contains(where: old.matches) {
      guard transition == turn else { return }
      listeners.removeAll(where: old.matches)
      if old.row.drag_leave != 0 { send(old, .localleave) }
    }
    // Keep processed ancestors at the end, even if a newly eligible
    // receiver now surrounds a child that already heard enter.
    for (ancestors, visit) in next.reversed().enumerated() {
      guard transition == turn else { return }
      let previous = listeners.firstIndex(where: visit.matches)
      let old = previous.map { listeners.remove(at: $0) }
      let index = listeners.count - ancestors
      listeners.insert(visit, at: index)
      if old == nil && visit.row.drag_enter != 0 { send(visit, .localenter) }
      guard transition == turn else { return }
      guard visit.row.drag_over != 0 else { continue }
      // A nested proposal during enter still owes the first over.
      listeners[index].sentOver = true
      if old?.sentOver != true || old?.client != visit.client || old?.offset != visit.offset {
        send(visit, .localover)
      }
    }
  }

  func exitAfterHandoff(from owner: AnyObject) {
    guard root === owner else { return }
    let turn = transition
    DispatchQueue.main.async { [weak self] in
      guard let self, transition == turn, item?.preview === self else { return }
      finish()
    }
  }

  func finish() {
    update([])
    if listeners.isEmpty && item?.preview === self { item?.preview = nil }
  }
}

@MainActor
extension LocalLinkTransfer {
  func exit(_ root: AnyObject) {
    if (preview as? LinkPreview)?.root === root { preview?.finish() }
  }

  func propose(_ path: DropPath, on host: SessionView, root: AnyObject, scene: Snapshot) {
    guard !ended else { return }
    guard !path.listeners.isEmpty else {
      if path.hitRoot {
        preview?.finish()
      } else {
        exit(root)
      }
      return
    }
    let current: LinkPreview
    if let old = preview as? LinkPreview, old.owns(host, scene) {
      current = old
    } else {
      preview?.finish()
      guard !ended, preview == nil else { return }
      current = LinkPreview(host, self, scene)
      preview = current
    }
    current.root = root
    current.update(path.listeners)
  }

  func commit(_ path: DropPath, on host: SessionView, scene: Snapshot) -> Bool {
    guard !ended else { return false }
    let current = end() as? LinkPreview
    defer { current?.finish() }
    guard let visit = path.receiver else { return false }
    let wire = dropValue(client: visit.client, offset: visit.offset)
    let previewed =
      current?.owns(host, scene) == true
      && current?.listeners.contains(where: visit.matches) == true
    let kind: SceneNativeEvent = previewed ? .localdroppreviewed : .localdrop
    guard host.postLocalDrag(visit.row.node, kind, wire, scene) else { return false }
    // Once queued, the engine decides whether the receiver gets drop or leave.
    if previewed, let current {
      current.listeners.removeAll(where: visit.matches)
    }
    return true
  }
}
