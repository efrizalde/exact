extension Snapshot {
  func sideText(_ id: UInt32, _ table: SceneTable) -> String {
    stringBytes { exact_snapshot_side_text(raw, table.rawValue, UInt64(id), $0) }
  }
}
