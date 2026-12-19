import AVFoundation
import UIKit

/// A hidden media leaf owns playback for one mounted generation.
final class SceneAudioView: UIView {
  private var player: AVPlayer?
  private var endObserver: NSObjectProtocol?
  private var source = ""
  private var paused = true
  private var looping = false
  private var ended = false
  private var foreground = false
  private var rate: Float = 1

  override func didMoveToWindow() {
    super.didMoveToWindow()
    let center = NotificationCenter.default
    center.removeObserver(self)
    guard let window else { return suspend() }
    if let scene = window.windowScene {
      center.addObserver(
        self, selector: #selector(suspend), name: UIScene.didEnterBackgroundNotification,
        object: scene)
      center.addObserver(
        self, selector: #selector(suspend), name: UIScene.didDisconnectNotification, object: scene)
      center.addObserver(
        self, selector: #selector(resume), name: UIScene.willEnterForegroundNotification,
        object: scene)
      if scene.activationState == .background || scene.activationState == .unattached {
        return suspend()
      }
    } else {
      center.addObserver(
        self, selector: #selector(suspend), name: UIApplication.didEnterBackgroundNotification,
        object: nil)
      center.addObserver(
        self, selector: #selector(resume), name: UIApplication.willEnterForegroundNotification,
        object: nil)
      if UIApplication.shared.applicationState == .background { return suspend() }
    }
    resume()
  }

  @objc private func suspend(_ notification: Notification? = nil) {
    foreground = false
    player?.pause()
  }

  @objc private func resume(_ notification: Notification? = nil) {
    foreground = true
    if !paused && !ended { player?.rate = rate }
  }

  func configure(
    source: String, flags: UInt32, volume: Float, rate: Float, bundle: URL = Bundle.main.bundleURL
  ) {
    let changed = self.source != source
    let wasPaused = paused
    let previousRate = self.rate
    if changed {
      stop()
      self.source = source
      guard let url = Self.url(source, bundle: bundle) else { return }
      install(url)
    }
    guard let player else { return }
    paused = flags & 1 != 0
    looping = flags & 2 != 0
    self.rate = rate
    let muted = flags & 4 != 0
    if player.isMuted != muted { player.isMuted = muted }
    if player.volume != volume { player.volume = volume }
    if !paused && ended && wasPaused {
      ended = false
      player.seek(to: .zero)
    }
    if paused || !foreground {
      if player.rate != 0 { player.pause() }
    } else if !ended && (changed || wasPaused || previousRate != rate) {
      player.rate = rate
    }
  }

  private func install(_ url: URL) {
    let item = AVPlayerItem(url: url)
    player = AVPlayer(playerItem: item)
    endObserver = NotificationCenter.default.addObserver(
      forName: AVPlayerItem.didPlayToEndTimeNotification, object: item, queue: .main
    ) { [weak self, weak item] _ in
      MainActor.assumeIsolated {
        guard let self, let item, let player = self.player, player.currentItem === item else {
          return
        }
        self.ended = !self.looping
        if self.looping {
          player.seek(to: .zero)
          if self.foreground && !self.paused { player.rate = self.rate }
        }
      }
    }
  }

  func stop() {
    if let endObserver { NotificationCenter.default.removeObserver(endObserver) }
    endObserver = nil
    player?.pause()
    player?.replaceCurrentItem(with: nil)
    player = nil
    source = ""
    ended = false
  }

  deinit {
    if let endObserver { NotificationCenter.default.removeObserver(endObserver) }
    player?.pause()
    player?.replaceCurrentItem(with: nil)
  }

  private static func url(_ source: String, bundle: URL = Bundle.main.bundleURL) -> URL? {
    if let url = URL(string: source), let scheme = url.scheme?.lowercased(), scheme != "app" {
      guard ["https", "http"].contains(scheme), url.host?.isEmpty == false else { return nil }
      return url
    }
    var path = source
    if path.hasPrefix("app:/") { path.removeFirst(5) }
    while path.hasPrefix("./") { path.removeFirst(2) }
    if path.hasPrefix("assets/") { path.removeFirst(7) }
    guard !path.isEmpty, !path.contains(":"), !path.contains("%"), !path.contains("\\"),
      !path.split(separator: "/", omittingEmptySubsequences: false).contains(where: {
        $0.isEmpty || $0.hasPrefix(".")
      })
    else { return nil }
    let root = bundle.appendingPathComponent("assets").resolvingSymlinksInPath()
    let file = root.appendingPathComponent(path).resolvingSymlinksInPath()
    guard file.path.hasPrefix(root.path + "/"), FileManager.default.fileExists(atPath: file.path)
    else { return nil }
    return file
  }
}

extension SessionView {
  func audioType(_ id: UInt32) -> UIView.Type? {
    let audio: ExactSceneAudioPlayback? = snapshot?.row(id, .audioplayback)
    return audio == nil ? nil : SceneAudioView.self
  }

  func syncAudio(_ id: UInt32) {
    guard let view = views[id] as? SceneAudioView else { return }
    guard let snapshot, let audio: ExactSceneAudioPlayback = snapshot.row(id, .audioplayback),
      let media: ExactSceneVideoMedia = snapshot.row(id, .videomedia)
    else { return view.stop() }
    let source = stringBytes {
      exact_snapshot_side_text(snapshot.raw, SceneTable.videomedia.rawValue, UInt64(id), $0)
    }
    view.configure(source: source, flags: media.flags, volume: audio.volume, rate: audio.rate)
  }
}
