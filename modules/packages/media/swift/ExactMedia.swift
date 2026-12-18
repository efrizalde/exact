// Native Apple (iOS/macOS) audio-slice session adapter for `@exact/media`
// (LLP 1209.003 D1 row 9, LLP 1172.008 E2/E3/E7/E12, LLP 1172.008.000 §3.5).
// Conforms directly to generated `ExactMediaAudioSlice` with zero camera types linked (P9),
// zero `@MainActor` on `ExecutionAffinity::Pool` methods, `AVAudioSession` holders counted by
// the process's `ExactMediaAudioSessions` and serialized with activation, bounded duration, rollback on
// start failure, and guaranteed audio-session teardown + temp-file unlink in `destroy(sessionId:)` and `deinit`.

import ExactModules
import Foundation
import os

#if canImport(AVFoundation)
  import AVFoundation
#endif

/// Activates and deactivates the platform audio session for `ExactMediaAudioSessions`.
public protocol ExactMediaAudioSessionActivation: Sendable {
  func activate() throws
  func deactivate()
}

/// The platform audio session: `AVAudioSession` on iOS; elsewhere there is none to activate.
public struct ExactMediaSystemAudioSession: ExactMediaAudioSessionActivation {
  public init() {}

  public func activate() throws {
    #if os(iOS) && canImport(AVFoundation)
      let audioSession = AVAudioSession.sharedInstance()
      try audioSession.setCategory(.playAndRecord, mode: .default, options: [.defaultToSpeaker])
      try audioSession.setActive(true)
    #endif
  }

  public func deactivate() {
    #if os(iOS) && canImport(AVFoundation)
      try? AVAudioSession.sharedInstance().setActive(false, options: [.notifyOthersOnDeactivation])
    #endif
  }
}

/// The recording sessions holding an audio session, so destroying an idle session or stopping
/// one recording never deactivates another session's recording. Activation and its rollback
/// run inside the same lock as the holder-count transition, so a release that empties the set
/// cannot deactivate after a later acquire has activated: activation always follows the count.
public final class ExactMediaAudioSessions: Sendable {
  /// The holders of the platform audio session. `AVAudioSession` is one per process, so its
  /// holders are counted once per process: every media session not given another coordinator
  /// shares this one, whichever host made it.
  public static let process = ExactMediaAudioSessions()

  private let activation: any ExactMediaAudioSessionActivation
  private let holders = OSAllocatedUnfairLock<Set<ObjectIdentifier>>(initialState: [])

  public init(activation: any ExactMediaAudioSessionActivation = ExactMediaSystemAudioSession()) {
    self.activation = activation
  }

  /// How many sessions hold the audio session.
  public var holderCount: Int { holders.withLock { $0.count } }

  func acquire(holder: ObjectIdentifier) throws {
    try holders.withLock { set in
      guard !set.contains(holder) else { return }
      if set.isEmpty {
        // Throws before the insert: a failed activation leaves the count unchanged.
        try activation.activate()
      }
      set.insert(holder)
    }
  }

  func release(holder: ObjectIdentifier) {
    holders.withLock { set in
      guard set.remove(holder) != nil, set.isEmpty else { return }
      activation.deactivate()
    }
  }
}

/// Session-scoped Apple voice-note audio capture adapter conforming to `ExactMediaAudioSlice`.
public final class ExactMediaSession: ExactMediaAudioSlice, Sendable {
  public let packageId: String = "@exact/media"
  public let sliceName: String = "audio"
  public static let maxRecordingDurationMs: Int64 = 10 * 60 * 1000

  #if canImport(AVFoundation) && !os(tvOS)
    private struct RecorderBox: @unchecked Sendable {
      let recorder: AVAudioRecorder
    }
  #endif

  private struct State: Sendable {
    var destroyed: Bool = false
    var recording: Bool = false
    var recordingToken: UInt64 = 0
    var holdsAudioSession: Bool = false
    var startedAtNs: UInt64 = 0
    var tempFiles: [URL] = []
    #if canImport(AVFoundation) && !os(tvOS)
      var audioRecorder: RecorderBox?
    #endif
  }

  private let lock: OSAllocatedUnfairLock<State>
  private let tempDirectory: URL
  let audioSessions: ExactMediaAudioSessions

  /// A session counted among `audioSessions`' holders: the process's platform audio session
  /// unless a test gives it an isolated coordinator.
  public init(
    audioSessions: ExactMediaAudioSessions = .process,
    tempDirectory: URL = FileManager.default.temporaryDirectory
  ) {
    self.lock = OSAllocatedUnfairLock(initialState: State())
    self.tempDirectory = tempDirectory
    self.audioSessions = audioSessions
  }

  deinit {
    teardownInternal()
  }

  public func startAudioRecording(
    context _: CallContext,
    args: ExactMedia_StartAudioRecordingArgs
  ) async throws {
    try ensureAlive()
    try args.validate()
    #if os(tvOS)
      throw ModuleCallError.declaredRefusal(
        reason: "No local camera or microphone capture on tvOS."
      )
    #elseif canImport(AVFoundation)
      let fileUrl = tempDirectory.appendingPathComponent("exact-media-\(UUID().uuidString).m4a")
      let token: UInt64 = try lock.withLock { st in
        if st.destroyed {
          throw ModuleCallError.custom(
            code: "SESSION_DESTROYED",
            message: "@exact/media session is destroyed"
          )
        }
        if st.recording {
          throw ModuleCallError.custom(
            code: "AlreadyRecording",
            message: "audio recording already active in session"
          )
        }
        st.recording = true
        st.recordingToken &+= 1
        st.startedAtNs = DispatchTime.now().uptimeNanoseconds
        st.tempFiles.append(fileUrl)
        return st.recordingToken
      }

      let holderId = ObjectIdentifier(self)
      var acquiredAudioSession = false
      do {
        try audioSessions.acquire(holder: holderId)
        acquiredAudioSession = true
        // Activation can wait; hold `lock` across the destroyed check, recording token fence,
        // recorder creation, start, and publication so `destroy()` or `stopAudioRecording()`
        // cannot slip between activation and publication.
        try lock.withLock { st in
          guard !st.destroyed else {
            throw ModuleCallError.custom(
              code: "SESSION_DESTROYED",
              message: "@exact/media session is destroyed"
            )
          }
          guard st.recording && st.recordingToken == token else {
            throw ModuleCallError.custom(
              code: "Cancelled",
              message: "audio recording was stopped while activating audio session"
            )
          }
          st.holdsAudioSession = true
          let recorder = try AVAudioRecorder(url: fileUrl, settings: Self.recorderSettings())
          let maxDurationSec = Double(Self.maxRecordingDurationMs) / 1000.0
          guard recorder.record(forDuration: maxDurationSec) else {
            throw ModuleCallError.custom(
              code: "RecordStartFailed",
              message: "AVAudioRecorder failed to start"
            )
          }
          st.audioRecorder = RecorderBox(recorder: recorder)
        }
      } catch {
        let shouldRelease = lock.withLock { st -> Bool in
          let owned = st.recordingToken == token
          if owned {
            st.recording = false
            st.audioRecorder = nil
            let held = st.holdsAudioSession
            st.holdsAudioSession = false
            st.tempFiles.removeAll { $0 == fileUrl }
            return held
          }
          st.tempFiles.removeAll { $0 == fileUrl }
          return false
        }
        if (acquiredAudioSession && !lock.withLock({ $0.holdsAudioSession })) || shouldRelease {
          audioSessions.release(holder: holderId)
        }
        try? FileManager.default.removeItem(at: fileUrl)
        throw error
      }
    #else
      throw ModuleCallError.declaredRefusal(
        reason: "AVFoundation is unavailable on this platform"
      )
    #endif
  }

  public func stopAudioRecording(
    context _: CallContext,
    args: ExactMedia_StopAudioRecordingArgs
  ) async throws -> RecordingOutput {
    try ensureAlive()
    try args.validate()
    #if canImport(AVFoundation) && !os(tvOS)
      let (recorder, startedNs, heldSession) = try lock.withLock {
        st -> (RecorderBox?, UInt64, Bool) in
        guard st.recording else {
          throw ModuleCallError.custom(
            code: "NotRecording",
            message: "no active recording in session"
          )
        }
        st.recording = false
        st.recordingToken &+= 1
        let rec = st.audioRecorder
        st.audioRecorder = nil
        let held = st.holdsAudioSession
        st.holdsAudioSession = false
        return (rec, st.startedAtNs, held)
      }
      recorder?.recorder.stop()
      if heldSession {
        audioSessions.release(holder: ObjectIdentifier(self))
      }
      return Self.recordedOutput(
        startedNs: startedNs,
        stoppedNs: DispatchTime.now().uptimeNanoseconds,
        file: recorder?.recorder.url
      )
    #else
      throw ModuleCallError.declaredRefusal(
        reason: "AVFoundation is unavailable on this platform"
      )
    #endif
  }

  #if canImport(AVFoundation) && !os(tvOS)
    /// The recorder's settings: AAC in an MPEG-4 audio file.
    static func recorderSettings() -> [String: Any] {
      [
        AVFormatIDKey: Int(kAudioFormatMPEG4AAC),
        AVSampleRateKey: 48_000,
        AVNumberOfChannelsKey: 1,
        AVEncoderAudioQualityKey: AVAudioQuality.high.rawValue,
      ]
    }
  #endif

  /// A stopped recording's output: its length, bounded by `maxRecordingDurationMs`, and
  /// whether the file holds fragmented framing, read from its top-level boxes. A recorder
  /// writes one `moov` box when it stops, so its file is not fragmented.
  static func recordedOutput(startedNs: UInt64, stoppedNs: UInt64, file: URL?) -> RecordingOutput {
    let elapsedNs = stoppedNs >= startedNs ? stoppedNs - startedNs : 0
    let elapsedMs = Int64(clamping: elapsedNs / 1_000_000)
    let fragmented = file.map { topLevelBoxes(of: $0).contains("moof") } ?? false
    return RecordingOutput(
      durationMs: min(Self.maxRecordingDurationMs, elapsedMs),
      fragmentedMp4: fragmented,
      path: nil
    )
  }

  /// The four-character types of an ISO base media file's top-level boxes, in order; empty
  /// for a file that cannot be read.
  static func topLevelBoxes(of file: URL) -> [String] {
    guard let data = try? Data(contentsOf: file, options: .mappedIfSafe) else { return [] }
    var types: [String] = []
    var offset = 0
    while offset + 8 <= data.count {
      let word = { (at: Int, count: Int) -> UInt64 in
        data[data.startIndex + at..<data.startIndex + at + count].reduce(0) { $0 << 8 | UInt64($1) }
      }
      var size = word(offset, 4)
      let type = String(
        decoding: data[data.startIndex + offset + 4..<data.startIndex + offset + 8], as: UTF8.self)
      if size == 1, offset + 16 <= data.count {
        size = word(offset + 8, 8)
      } else if size == 0 {
        size = UInt64(data.count - offset)
      }
      guard size >= 8, size <= UInt64(data.count - offset) else { break }
      types.append(type)
      offset += Int(size)
    }
    return types
  }

  public func destroy(sessionId _: UInt64) async {
    teardownInternal()
  }

  private func teardownInternal() {
    #if canImport(AVFoundation) && !os(tvOS)
      let snapshot = lock.withLock { st -> (RecorderBox?, [URL], Bool) in
        st.destroyed = true
        st.recording = false
        st.recordingToken &+= 1
        let rec = st.audioRecorder
        let files = st.tempFiles
        let held = st.holdsAudioSession
        st.audioRecorder = nil
        st.holdsAudioSession = false
        st.tempFiles.removeAll()
        return (rec, files, held)
      }
      snapshot.0?.recorder.stop()
      if snapshot.2 {
        audioSessions.release(holder: ObjectIdentifier(self))
      }
      for url in snapshot.1 {
        try? FileManager.default.removeItem(at: url)
      }
    #else
      let files = lock.withLock { st -> [URL] in
        st.destroyed = true
        st.recording = false
        st.holdsAudioSession = false
        let all = st.tempFiles
        st.tempFiles.removeAll()
        return all
      }
      for url in files {
        try? FileManager.default.removeItem(at: url)
      }
    #endif
  }

  private func ensureAlive() throws {
    let destroyed = lock.withLock { $0.destroyed }
    if destroyed {
      throw ModuleCallError.custom(
        code: "SESSION_DESTROYED",
        message: "@exact/media session is destroyed"
      )
    }
  }
}
