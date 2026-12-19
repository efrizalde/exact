// A responder change can call take again. Finish this batch before taking a newer scene.
struct AppWindowUpdates {
  typealias Update = (
    kind: UInt32, arg: UInt32, value: UInt32, request: UInt64, generation: UInt32, source: UInt32,
    sourceGeneration: UInt32
  )
  private var applying = false

  @MainActor func drain(
    _ host: SessionView, _ session: UnsafeMutableRawPointer,
    _ shown: UnsafePointer<ExactSceneAcknowledgement>? = nil
  ) -> Bool {
    guard !applying else { return false }
    var updates: [Update] = []
    withUnsafeMutablePointer(to: &updates) { buffer in
      exact_worker_take_window_updates(session, shown, buffer) {
        context, kind, arg, value, request, generation, source, sourceGeneration in
        context!.assumingMemoryBound(to: [Update].self).pointee.append(
          (kind, arg, value, request, generation, source, sourceGeneration))
      }
    }
    guard !updates.isEmpty else { return true }
    host.windowUpdates.applying = true
    defer { host.windowUpdates.applying = false }
    var reveal = MacReveal()
    var url = MacURLCommand()
    var field = MacFieldCommand()
    var replacement = MacTextReplacement(host, updates.compactMap { $0.kind == 61 ? $0.arg : nil })
    let finish = holdWorkerEdits(session, replacement)
    defer { finish?() }
    for update in updates {
      let selection = field.consume(host, update.kind, update.arg, replacement)
      if !replacement.consume(host, update.kind, update.arg) && !selection
        && !url.consume(host, update.kind, update.arg)
      {
        if update.kind == 0 {
          applyWorkerDialog(host, update)
        } else {
          applyWorkerHostCommand(host, update, &reveal)
        }
      }
      guard !host.retired, session == host.session else { return false }
    }
    return true
  }
}
