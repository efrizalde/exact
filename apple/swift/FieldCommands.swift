import UIKit

extension SessionView {
  // Concrete overloads are linked only for the commands the plan uses.
  @inline(__always) private func applyEditorCommand<T>(_: T, _: UInt32) {}
  @inline(__always) private func selectRange<T>(_: T, _: UInt32, _: UInt32) {}
  @inline(__always) private func applyWindowScheme<T>(_ argument: T) {}
  @inline(__always) private func replaceTextCommand<T>(_ batch: T) -> Bool { false }
  @inline(__always) private func openURLCommand<T>(_ batch: T) {}
  @inline(__always) private func revealElement<T>(_ batch: T) {}
  @inline(__always) private func selectEditorText<T>(_ id: T) {}

  @discardableResult
  func applyFieldCommands(_ owner: UnsafeMutableRawPointer, _ ack: ExactSceneAcknowledgement?)
    -> Bool
  {
    guard session == owner else { return false }
    // Responder changes may reenter the host. Finish borrowing Core first.
    var commands: [(UInt32, UInt32)] = []
    let receive: @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32) -> Void = {
      context, kind, argument in
      context!.assumingMemoryBound(to: [(UInt32, UInt32)].self).pointee.append((kind, argument))
    }
    _ = withUnsafeMutablePointer(to: &commands) { buffer in
      if var ack {
        return acknowledgeFieldCommands(owner, &ack, buffer, receive)
      }
      return takeFieldCommands(owner, buffer, receive)
    }
    var sharing = shareCommands(self)
    var explicit = false
    var start = commands.startIndex
    for (index, command) in commands.enumerated() {
      guard session == owner else { return true }
      let (kind, argument) = command
      switch kind {
      case 1:
        applyWindowScheme(argument)
      case 2, 3:
        explicit = true
        applyEditorCommand(kind, argument)
      case 16...47, 56, Float.leastNormalMagnitude.bitPattern...:
        revealElement(commands[start...index])
      case 65:
        if replaceTextCommand(commands[start...index]) { explicit = true }
      case 68:
        if index == start + 2, commands[start].0 == 66, commands[start + 1].0 == 67 {
          selectRange(commands[start].1, commands[start + 1].1, argument)
        }
      case 48...52, 54, 55, 57, 58, 61...64, 66, 67:
        continue
      case 59:
        openURLCommand(commands[start...index])
      case 60:
        explicit = true
        selectEditorText(argument)
      default:
        sharing.apply(self, kind, argument)
      }
      start = index + 1
    }
    return explicit
  }
}

private struct NoShareCommands {
  @inline(__always) func apply(_: SessionView, _: UInt32, _: UInt32) {}
}

@inline(__always) private func shareCommands<T: UIView>(_: T) -> NoShareCommands {
  NoShareCommands()
}
