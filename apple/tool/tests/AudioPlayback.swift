extension SceneAudioView {
  fileprivate func checkPlayback(_ bundle: URL) throws {
    let source = "app:/assets/quiet.wav"
    let file = bundle.appendingPathComponent("assets/quiet.wav")
    let format = AVAudioFormat(standardFormatWithSampleRate: 8000, channels: 1)!
    let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 2000)!
    buffer.frameLength = buffer.frameCapacity
    buffer.floatChannelData![0].initialize(repeating: 0, count: Int(buffer.frameLength))
    let output = AVAudioFormat(
      commonFormat: .pcmFormatInt16, sampleRate: 8000, channels: 1, interleaved: true)!
    try AVAudioFile(forWriting: file, settings: output.settings).write(from: buffer)
    precondition(Self.url(source, bundle: bundle) == file.resolvingSymlinksInPath())
    precondition(Self.url("app:/../quiet.wav", bundle: bundle) == nil)
    precondition(Self.url("https://example.org/song.mp3")?.scheme == "https")
    resume()
    configure(source: source, flags: 7, volume: 0.4, rate: 1.5, bundle: bundle)
    guard let player, let item = player.currentItem else { fatalError("no player") }
    precondition(player.rate == 0 && player.volume == 0.4 && player.isMuted)
    @MainActor final class Counter { var ends = 0 }
    let counter = Counter()
    let center = NotificationCenter.default
    let observer = center.addObserver(
      forName: AVPlayerItem.didPlayToEndTimeNotification, object: item, queue: .main
    ) { _ in MainActor.assumeIsolated { counter.ends += 1 } }
    defer { center.removeObserver(observer) }
    configure(source: source, flags: 6, volume: 0.4, rate: 1.5)
    func waitForEnds(_ count: Int) {
      let deadline = Date(timeIntervalSinceNow: 10)
      while counter.ends < count {
        precondition(Date() < deadline, "expected \(count) completions, got \(counter.ends)")
        RunLoop.main.run(mode: .default, before: deadline)
      }
    }
    waitForEnds(2)
    suspend()
    precondition(player.rate == 0)
    resume()
    precondition(player.rate == 1.5)
    configure(source: source, flags: 1, volume: 0.7, rate: 1)
    precondition(player.rate == 0 && !player.isMuted && player.volume == 0.7)
    configure(source: source, flags: 0, volume: 1, rate: 1)
    waitForEnds(3)
    suspend()
    resume()
    precondition(player.rate == 0, "foregrounding restarted a finished track")
    configure(source: source, flags: 1, volume: 1, rate: 1)
    configure(source: source, flags: 0, volume: 1, rate: 1)
    waitForEnds(4)
    configure(source: "", flags: 1, volume: 1, rate: 1)
    precondition(player.currentItem == nil && player.rate == 0)
    configure(source: source, flags: 6, volume: 1, rate: 1, bundle: bundle)
    guard let replacement = self.player, replacement !== player else {
      fatalError("no replacement")
    }
    stop()
    center.post(name: AVPlayerItem.didPlayToEndTimeNotification, object: item)
    resume()
    precondition(
      self.player == nil && replacement.currentItem == nil && replacement.rate == 0
        && endObserver == nil)
  }
}

@main
struct AudioPlayback {
  @MainActor static func main() throws {
    let files = FileManager.default
    let bundle = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try files.createDirectory(
      at: bundle.appendingPathComponent("assets"), withIntermediateDirectories: true)
    defer { try? files.removeItem(at: bundle) }
    weak var retired: SceneAudioView?
    try autoreleasepool {
      let view = SceneAudioView()
      retired = view
      try view.checkPlayback(bundle)
    }
    precondition(retired == nil)
    print("audio playback passed")
  }
}
