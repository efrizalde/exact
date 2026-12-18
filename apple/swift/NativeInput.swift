import UIKit

#if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
  typealias NativeTarget = ShownTarget

  // Every selected native event source uses the authority for this revision.
  func publishShownInputs(_ snapshot: Snapshot, _ session: UnsafeMutableRawPointer?) {
    if let session {
      snapshot.authority = exact_session_shown_identity(session).map(ShownAuthority.init)
    }
  }
#else
  struct NativeTarget {
    var target: ExactSceneTarget
  }
#endif

extension Snapshot {
  func nativeTarget(_ id: UInt32) -> NativeTarget? {
    guard let node = node(id) else { return nil }
    let target = ExactSceneTarget(revision: header.revision, node: id, generation: node.generation)
    #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
      return shown(target)
    #else
      return NativeTarget(target: target)
    #endif
  }
}

extension SessionView {
  @discardableResult func nativeInput(
    _ input: NativeTarget, _ kind: SceneNativeEvent, request: UInt64 = 0,
    value: String = "", reportError: Bool = true
  ) -> Bool {
    guard postNativeInput(input, kind, request: request, value: value, reportError: reportError)
    else { return false }
    #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
      runPosted(shown: true, activation: kind == .submit)
    #else
      runPosted(activation: kind == .submit)
    #endif
    return true
  }

  func postNativeInput(
    _ input: NativeTarget, _ kind: SceneNativeEvent, request: UInt64 = 0,
    value: String = "", reportError: Bool = true
  ) -> Bool {
    guard let session else { return false }
    var target = input.target
    let bytes = Array(value.utf8)
    #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
      var queued = false
      let accepted = bytes.withUnsafeBufferPointer {
        exact_session_native(
          session, &target, input.authority.raw, kind.rawValue, request,
          $0.baseAddress, $0.count, &queued)
      }
    #else
      let accepted = bytes.withUnsafeBufferPointer {
        exact_session_native(session, &target, kind.rawValue, request, $0.baseAddress, $0.count)
      }
      let queued = accepted
    #endif
    if !accepted && reportError { refuse(sessionError()) }
    guard queued else { return false }
    #if RESIDENT
      hostWitness.delivered()
    #endif
    return true
  }
}
