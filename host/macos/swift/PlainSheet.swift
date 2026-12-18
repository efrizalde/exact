private struct SheetSource {
  struct Sample: Equatable {
    @MainActor func submit(
      _ session: UnsafeMutableRawPointer, _ id: ExactContentOwnerId,
      _ report: UnsafePointer<ExactOwnerSample>
    ) -> Int32 {
      exact_session_update_owner(session, id, report)
    }
  }
  func sample(_ pane: AppRoutePane, _ host: SessionView, safe: NSEdgeInsets) -> Sample? { Sample() }
  func changed(_ pane: AppRoutePane, _ host: SessionView) {}
}
