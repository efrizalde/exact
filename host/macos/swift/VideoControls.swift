import AVKit
import AppKit

func macVideoKeyView(_ view: NSView) -> NSView? {
  (view as? SceneVideoView)?.controls
}

// AVKit can make an inline button the responder without asking its player view.
func macVideoBlocksFocus(_ responder: NSResponder?) -> Bool {
  guard let view = responder as? NSView else { return false }
  for case let video as SceneVideoView in sequence(first: view, next: \.superview) {
    return video.disabled || video.isHiddenOrHasHiddenAncestor
  }
  return false
}

private final class VideoTransport: AVPlayerView {
  private var enabled: Bool {
    !isHiddenOrHasHiddenAncestor && (superview as? SceneVideoView)?.disabled == false
  }

  override var acceptsFirstResponder: Bool { enabled && super.acceptsFirstResponder }
  override func becomeFirstResponder() -> Bool { enabled && super.becomeFirstResponder() }
}

extension SceneVideoView {
  /// Show AVKit's inline transport over the picture, or retire it. The queue, its current
  /// item and its playhead stay with the view across changes to `controls` and `object-fit`.
  func presentPlaybackControls(_ shown: Bool) {
    let existing = controls as? AVPlayerView
    guard shown, let player else {
      existing?.player = nil
      existing?.removeFromSuperview()
      controls = nil
      return
    }
    let face = existing ?? VideoTransport(frame: bounds)
    if existing == nil {
      face.controlsStyle = .inline
      face.allowsPictureInPicturePlayback = false
      face.updatesNowPlayingInfoCenter = false
      // Border layers belong to this view's layer and stay above the transport.
      face.wantsLayer = true
      face.layer?.zPosition = -1
      addSubview(face)
      controls = face
    }
    if face.videoGravity != playerLayer.videoGravity {
      face.videoGravity = playerLayer.videoGravity
    }
    if face.player !== player { face.player = player }
    if face.frame != bounds { face.frame = bounds }

    // AVKit draws the picture to its own bounds. Intrinsic sizing can leave the picture
    // inside the box or past it, so show this view's layer below the transport instead.
    if playerLayer.frame != bounds, let overlay = face.contentOverlayView {
      overlay.wantsLayer = true
      overlay.layer?.masksToBounds = true
      overlay.layer?.backgroundColor = .black
      if playerLayer.superlayer !== overlay.layer { overlay.layer?.addSublayer(playerLayer) }
      if playerLayer.player !== player { playerLayer.player = player }
    } else {
      playerLayer.player = nil
      playerLayer.removeFromSuperlayer()
      face.contentOverlayView?.layer?.backgroundColor = nil
    }
  }
}
