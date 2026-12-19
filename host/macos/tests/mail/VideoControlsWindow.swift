import AVKit

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing window or wrong list owner")
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func video(_ name: String) -> SceneVideoView? {
      find(name).flatMap { host.views[$0] as? SceneVideoView }
    }
    func transport(_ view: SceneVideoView) -> AVPlayerView? {
      view.subviews.compactMap { $0 as? AVPlayerView }.first
    }
    func hit(_ view: SceneVideoView) -> NSView? {
      let centre = NSPoint(x: view.bounds.midX, y: view.bounds.midY)
      return view.hitTest(view.convert(centre, to: view.superview))
    }
    func until(_ label: @autoclosure () -> String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while true {
        window.layoutIfNeeded()
        if ready() { return }
        if Date() > deadline {
          fatalError("waiting for \(label()), \(host.testIds.values.sorted())")
        }
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
      }
    }
    func press(_ name: String) {
      guard let id = find(name), host.performAccessiblePress(id) else {
        fatalError("press \(name) refused")
      }
    }
    func still(_ view: SceneVideoView) -> Any? {
      prepareMacVideoSnapshot(view)
      return view.layer?.sublayers?.first?.contents
    }
    func ready(_ name: String) -> SceneVideoView {
      until(name) { video(name)?.player?.currentItem?.status == .readyToPlay }
      return video(name)!
    }

    // `controls=false` keeps the picture on the view's own layer and passes clicks through.
    let plain = ready("plain")
    guard transport(plain) == nil, plain.controls == nil, hit(plain) == nil,
      plain.playerLayer.superlayer === plain.layer, plain.playerLayer.player === plain.player
    else { fatalError("a video without controls shows a transport") }

    // A video without pointer events, a disabled one and one in an inert subtree hand the
    // transport no click, and the last takes clicks while its ancestor is not inert.
    for name in ["untouchable", "disabled", "frozen"] {
      let view = ready(name)
      until("\(name) transport") { transport(view) != nil }
      guard hit(view) == nil else { fatalError("the \(name) video takes a click") }
    }
    // Pointer events gate only the pointer, so a video without them keeps its transport for
    // assistive technology and the keyboard. A disabled video's transport answers neither, and
    // neither does an inert one's.
    func focuses(_ view: SceneVideoView) -> Bool {
      let face = transport(view)!
      defer { _ = window.makeFirstResponder(nil) }
      _ = window.makeFirstResponder(face)
      return (window.firstResponder as? NSView)?.isDescendant(of: face) == true
    }
    for (name, usable) in [("untouchable", true), ("disabled", false)] {
      let view = video(name)!
      let button = NSButton(title: "Playback", target: nil, action: nil)
      transport(view)!.contentOverlayView!.addSubview(button)
      defer { button.removeFromSuperview() }
      func includesButton(_ children: [Any]?) -> Bool {
        children?.contains { ($0 as AnyObject) === button.cell } == true
      }
      guard includesButton(host.accessibilityChildren()) == usable,
        includesButton(view.accessibilityChildren()) == usable,
        usable || !includesButton(view.accessibilityVisibleChildren()),
        usable || !includesButton(view.accessibilityChildrenInNavigationOrder())
      else { fatalError("the \(name) video's playback controls are exposed: \(!usable)") }
      _ = window.makeFirstResponder(button)
      guard (window.firstResponder === button) == usable else {
        fatalError("wrong focus on \(name) button")
      }
      _ = window.makeFirstResponder(nil)
      guard focuses(view) == usable else {
        fatalError("the \(name) video's playback controls take key focus: \(!usable)")
      }
    }
    host.rebuildKeyViewLoopIfNeeded()
    let lastButton = host.views[find("thaw")!]!
    window.selectKeyView(following: lastButton)
    guard let next = transport(video("untouchable")!), lastButton.nextKeyView === next,
      (window.firstResponder as? NSView)?.isDescendant(of: next) == true
    else { fatalError("Tab skipped the transport without pointer events") }
    _ = window.makeFirstResponder(nil)
    guard !focuses(video("frozen")!) else {
      fatalError("the inert video's playback controls take key focus")
    }
    let frozen = video("frozen")!
    let hidden = ready("hidden")
    // AVKit hides idle controls. Keep a native button in each overlay so the
    // test can follow its cell through changes to inert and aria-hidden.
    let markers = [frozen, hidden].map { view in
      let button = NSButton(title: "Playback", target: nil, action: nil)
      transport(view)!.contentOverlayView!.addSubview(button)
      return (view, button)
    }
    func checkTransport(_ exposed: Bool) {
      guard hit(hidden)?.isDescendant(of: transport(hidden)!) == true else {
        fatalError("aria-hidden blocked a click")
      }
      for (view, button) in markers {
        func includesButton(_ children: [Any]?) -> Bool {
          children?.contains { ($0 as AnyObject) === button.cell } == true
        }
        guard includesButton(host.accessibilityChildren()) == exposed,
          includesButton(view.accessibilityChildren()) == exposed,
          exposed || !includesButton(view.accessibilityVisibleChildren()),
          exposed || !includesButton(view.accessibilityChildrenInNavigationOrder())
        else {
          fatalError("wrong playback control exposure for \(view.nodeId), expected \(exposed)")
        }
      }
    }
    checkTransport(false)
    press("thaw")
    until("thawed transport") { hit(frozen)?.isDescendant(of: transport(frozen)!) == true }
    checkTransport(true)
    let thawed = transport(frozen)!
    _ = window.makeFirstResponder(thawed)
    guard (window.firstResponder as? NSView)?.isDescendant(of: thawed) == true else {
      fatalError("the thawed transport did not take focus")
    }
    press("thaw")
    until("frozen transport") { hit(frozen) == nil }
    guard (window.firstResponder as? NSView)?.isDescendant(of: thawed) != true else {
      fatalError("the transport kept focus after its ancestor became inert")
    }
    guard window.firstResponder === host else {
      fatalError("disabling playback controls lost document focus")
    }
    checkTransport(false)
    for (_, button) in markers { button.removeFromSuperview() }

    // A bound request shows and retires the transport around one player and playhead.
    let bound = ready("bound")
    guard let player = bound.player, transport(bound) == nil, hit(bound) == nil,
      still(bound) != nil
    else { fatalError("a bound video starts with a transport or draws no still") }
    // Play far enough that a playhead reset to zero cannot pass for the held one.
    press("play")
    until("playing") { player.rate > 0 && player.currentTime().seconds > 0.2 }
    press("play")
    until("paused") { player.rate == 0 }
    let held = player.currentTime().seconds
    func keepsPlayhead() -> Bool {
      bound.player === player && player.rate == 0
        && abs(player.currentTime().seconds - held) < 0.05
    }
    press("toggle")
    until("transport") { transport(bound) != nil }
    guard let shown = transport(bound), bound.controls === shown, shown.player === player,
      shown.controlsStyle == .inline, !shown.allowsPictureInPicturePlayback,
      !shown.updatesNowPlayingInfoCenter, (shown.layer?.zPosition ?? 0) < 0,
      shown.videoGravity == .resizeAspectFill, shown.frame == bound.bounds,
      bound.playerLayer.player == nil, bound.playerLayer.superlayer == nil,
      hit(bound)?.isDescendant(of: shown) == true
    else { fatalError("the transport does not own the picture and its clicks") }
    // A still above the transport would cover it, and a hidden video takes no click.
    bound.isHidden = true
    let hiddenHit = hit(bound)
    guard !focuses(bound) else { fatalError("a hidden transport took focus") }
    bound.isHidden = false
    guard bound.layer?.sublayers?.first?.contents == nil, still(bound) == nil, hiddenHit == nil
    else { fatalError("a still or a hidden view covers the transport") }
    until("playhead under the transport") { keepsPlayhead() }
    _ = window.makeFirstResponder(shown)
    guard (window.firstResponder as? NSView)?.isDescendant(of: shown) == true else {
      fatalError("shown transport did not take focus")
    }
    press("toggle")
    until("picture") { transport(bound) == nil }
    guard window.firstResponder === host else {
      fatalError("retiring controls lost document focus")
    }
    guard bound.controls == nil, shown.player == nil, shown.superview == nil, hit(bound) == nil,
      bound.playerLayer.player === player, bound.playerLayer.superlayer === bound.layer
    else { fatalError("a retired transport kept the player") }
    until("playhead without the transport") { keepsPlayhead() }

    // An intrinsic fit keeps the view's own picture between AVKit's picture and its transport.
    let first = ready("clip-0")
    until("row transport") { transport(first) != nil }
    guard let rowTransport = transport(first), let rowPlayer = first.player else {
      fatalError("a row video with controls has no transport")
    }
    until("intrinsic picture") {
      first.playerLayer.superlayer === rowTransport.contentOverlayView?.layer
    }
    guard rowTransport.player === rowPlayer, first.playerLayer.player === rowPlayer,
      first.playerLayer.frame.size == CGSize(width: 64, height: 48)
    else { fatalError("an unscaled picture left its natural size") }

    // A departing row gives up its transport, and the row that follows shows none.
    let rows = find("rows")!
    guard scriptAppScroll(host, rows, 2400), scriptAppScrollSettle(host, rows) else {
      fatalError("scroll refused")
    }
    let later = ready("clip-30")
    guard find("clip-0") == nil, rowTransport.player == nil, rowTransport.superview == nil,
      rowPlayer.currentItem == nil, transport(later) == nil, later.controls == nil,
      hit(later) == nil, later.playerLayer.superlayer === later.layer,
      later.playerLayer.player === later.player
    else { fatalError("a departing row kept its transport") }
    let laterPlayer = later.player
    press("mount")
    until("list removed") { find("rows") == nil }
    guard laterPlayer?.currentItem == nil, later.playerLayer.player == nil else {
      fatalError("removed list kept its player")
    }

    // A playhead reset reaches the player after the output that caused it has changed.
    guard keepsPlayhead() else { fatalError("the playhead moved after the transport retired") }

    // Playback and volume set from the transport outlast an authored change to neither,
    // and a finished clip stays in the queue for the transport to replay.
    press("toggle")
    until("transport for playback") { transport(bound) != nil }
    player.play()
    player.isMuted = false
    until("transport playback") { player.rate > 0 }
    press("toggle")
    until("picture during playback") { transport(bound) == nil }
    guard player.rate > 0, !player.isMuted else {
      fatalError("retiring the transport reset its playback")
    }
    player.seek(to: CMTime(seconds: 7.8, preferredTimescale: 600))
    until("end of the clip") { player.rate == 0 || player.currentItem == nil }
    guard player.currentItem != nil else { fatalError("a finished clip left the queue") }

    // A change to `loop` alone keeps the live player with its playhead, rate, mute and volume.
    // At a quarter speed a playhead that restarted from zero stays behind the held one.
    player.seek(
      to: CMTime(seconds: 4, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero
    )
    until("rewound") { abs(player.currentTime().seconds - 4) < 0.5 }
    press("play")
    until("authored playback") { player.rate > 0 }
    player.rate = 0.25
    player.volume = 0.34
    func survives(_ end: AVPlayer.ActionAtItemEnd, rate: Float, muted: Bool) -> Bool {
      bound.player === player && player.actionAtItemEnd == end
        && player.currentItem?.status == .readyToPlay && player.currentTime().seconds >= 3.9
        && player.rate == rate && player.isMuted == muted && player.volume == 0.34
    }
    func live() -> String {
      let end = player.actionAtItemEnd.rawValue
      let status = player.currentItem?.status.rawValue ?? -1
      let at = player.currentTime().seconds
      return "end \(end) item \(status) at \(at) rate \(player.rate) muted \(player.isMuted)"
        + " volume \(player.volume) same \(bound.player === player)"
    }
    press("loop")
    until("looping playback, \(live())") { survives(.advance, rate: 0.25, muted: false) }
    press("loop")
    until("playback that ends, \(live())") { survives(.pause, rate: 0.25, muted: false) }
    // Two changes to `loop` can reach the view before AVKit delivers the first one's item.
    // Two calls in one turn of the run loop do that, and end at the authored value.
    // Flags: 1 paused, 2 loop, 4 muted, 16 bundled.
    func changeLoop(_ flags: UInt32...) {
      for value in flags { bound.configure(source: bound.source, flags: value, fit: 3, label: "") }
    }
    changeLoop(4 | 16 | 2, 4 | 16)
    until("loop on and off, \(live())") { survives(.pause, rate: 0.25, muted: false) }
    // An authored pause and mute in the turn that changes `loop` still apply.
    player.isMuted = true
    press("swap")
    until("authored pause and mute, \(live())") { survives(.advance, rate: 0, muted: false) }
    changeLoop(1 | 16, 1 | 16 | 2)
    until("loop off and on, \(live())") { survives(.advance, rate: 0, muted: false) }

    // A retiring session releases a transport that is still showing.
    press("toggle")
    until("transport at shutdown") { transport(bound) != nil }
    let last = transport(bound)!
    host.teardownForTermination()
    guard last.player == nil, last.superview == nil, bound.controls == nil,
      player.currentItem == nil
    else { fatalError("retired session kept its transport") }
    print("Checked video controls shown, blocked, bound, looped, recycled, removed and shut down")
  }
}
