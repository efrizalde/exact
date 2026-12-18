// Admission uses the installed product's links. Defer opening the root so this
// session never lays out the sample viewport or runs the app's launch actions.
func deliverySessionRefusal(_ plan: Data) -> String? {
  let session = plan.withUnsafeBytes {
    createAppSession($0.bindMemory(to: UInt8.self).baseAddress, $0.count, 1, 1, 1, 17, false)
  }
  guard let session else { return "session creation failed" }
  defer { exact_session_free(session) }
  let error = stringBytes { exact_session_error(session, $0) }
  return error.isEmpty ? nil : error
}
