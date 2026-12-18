// Shared by the row inset and sidebar disclosure when image records are linked.
@inline(__always) func groupedSymbol(_ snapshot: Snapshot, _ child: ExactSceneNode) -> Bool {
  child.kind == SceneKind.image.rawValue
    && (snapshot.row(child.node, .imagesource) as ExactSceneImageSource?)?.kind == 2
}
