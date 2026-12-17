// Linked with image records. A leading symbol stays outside a grouped row's content edge.
@inline(__always) func groupedLeadingSymbol(_ snapshot: Snapshot, _ child: ExactSceneNode) -> Bool {
  child.kind == SceneKind.image.rawValue
    && (snapshot.row(child.node, .imagesource) as ExactSceneImageSource?)?.kind == 2
}
