extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing window") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(8)
      while !ready() {
        if Date() > deadline { fatalError("waiting for \(label)") }
        window.layoutIfNeeded()
        _ = RunLoop.main.run(mode: .default, before: deadline)
      }
    }
    let heights: [(String, CGFloat)] = [
      ("", 160.0), ("medium", 200), ("large", 400), (" medium   large ", 200),
      ("37.5% medium 100%", 150), ("128.5 300 large", 128.5), ("500", 400),
      ("fit-content large", 160),
    ]
    for (words, expected) in heights {
      precondition(MacSheetHeight(words)?.resolve(content: 160, available: 400) == expected)
    }
    guard MacSheetHeight("fit-content")?.resolve(content: 0, available: 400) == 240 else {
      fatalError("unmeasured fit-content")
    }
    for bad in ["0%", "101%", "300px", "NaN", "-1"] {
      precondition(MacSheetHeight(bad) == nil)
    }
    until("inbox") { find("open") != nil }
    let opener = host.views[find("open")!]!
    func press(_ name: String) {
      precondition(host.performAccessiblePress(find(name)!), name)
    }
    for (background, retiring) in [(true, false), (false, false), (false, true)] {
      let dialogs = MacDialogHost(background: background)
      dialogs.host = host
      host.dialogHostStorage = dialogs
      precondition(window.makeFirstResponder(opener))
      press("open")
      until("preview") { opener.isHiddenOrHasHiddenAncestor && find("ask") != nil }
      press("ask")
      if background {
        until("preview card") { dialogs.presentedCount == 1 }
        let parent = host.views[find("review")!]!
        let fullHeight = parent.bounds.height
        press("fill")
        until("half-height parent") { abs(parent.bounds.height - fullHeight / 2) < 1 }
        press("details")
        until("nested preview card") { dialogs.presentedCount == 2 }
        let child = host.views[find("detail-sheet")!]!
        guard abs(child.bounds.height - parent.bounds.height / 2) < 1 else {
          fatalError(
            "nested preview height \(child.bounds.height) in parent \(parent.bounds.height)")
        }
        for share in [0.75, 0.5] {
          press("resize-parent")
          until("nested preview resize") {
            abs(parent.bounds.height - fullHeight * share) < 1
              && abs(child.bounds.height - parent.bounds.height / 2) < 1
          }
          precondition(dialogs.presentedCount == 2)
        }
        press("done")
        until("preview child closed") { dialogs.openDialogIds.count == 1 }
        press("fill")
        press("finish")
        until("preview closed") {
          dialogs.openDialogIds.isEmpty && !opener.isHiddenOrHasHiddenAncestor
        }
        continue
      }
      until("dialog") { find("finish").flatMap { host.views[$0] }?.window?.sheetParent === window }
      let dialog = host.views[find("finish")!]!.window!
      let review = host.views[find("review")!]!
      precondition(window.styleMask.contains(.fullSizeContentView))
      precondition(host.bounds.height > window.contentLayoutRect.height)
      let presentations = dialogs.presentedCount
      func checkHeight(_ fraction: CGFloat, children: Int = 0) {
        let expected = window.contentLayoutRect.height * fraction
        until("sheet height \(expected)") {
          guard let content = dialog.contentView else { return false }
          return abs(content.bounds.height - expected) < 1
            && abs(review.frame.height - expected) < 1
        }
        precondition(dialog.title == "Finish preview?")
        precondition(review.window === dialog && dialog.sheetParent === window)
        precondition(dialogs.presentedCount == presentations + children)
      }
      func grabber() -> UInt32 {
        guard let row: ExactSceneDialog = host.snapshot?.row(find("review")!, .dialog) else {
          fatalError("missing sheet row")
        }
        return row.grabber
      }
      checkHeight(1)
      let initialGrabber = grabber()
      press("fill")
      checkHeight(0.5)
      precondition(grabber() == initialGrabber)
      press("resize")
      checkHeight(0.75)
      precondition(grabber() != initialGrabber)
      press("fill")
      checkHeight(1)
      press("resize")
      press("fill")
      checkHeight(0.5)
      press("details")
      until("nested sheet") { host.views[find("done")!]!.window?.sheetParent === dialog }
      let child = host.views[find("done")!]!.window!
      precondition(dialogs.inputWindow === child && dialog.sheetParent === window)
      precondition(
        abs(child.contentView!.bounds.height - dialog.contentLayoutRect.height / 2) < 1)
      for share in [0.75, 0.5] {
        press("resize-parent")
        checkHeight(share, children: 1)
        until("nested sheet resize") {
          abs(child.contentView!.bounds.height - dialog.contentLayoutRect.height / 2) < 1
        }
        precondition(child.sheetParent === dialog && dialogs.inputWindow === child)
      }
      if retiring {
        press("cancel-review")
        until("both sheets dismissed") {
          if child.sheetParent === dialog && dialog.sheetParent !== window {
            fatalError("presenter dismissed before its child")
          }
          return child.sheetParent == nil && dialog.sheetParent == nil
            && dialogs.openDialogIds.isEmpty
        }
        press("ask")
        until("review reopened") { review.window?.sheetParent === window }
      } else {
        press("done")
        until("nested sheet dismissal") {
          child.sheetParent == nil && dialogs.inputWindow === dialog
        }

        press("confirm")
        until("nested alert") { dialogs.inputWindow?.sheetParent === dialog }
        let alert = dialogs.inputWindow!
        precondition(dialog.attachedSheet === alert && dialog.sheetParent === window)
        dialog.endSheet(alert, returnCode: .alertFirstButtonReturn)
        until("nested alert dismissal") {
          alert.sheetParent == nil && dialogs.inputWindow === dialog
        }
      }
      press("fill")
      let closing = review.window!
      press("finish")
      until("reveal") { !opener.isHiddenOrHasHiddenAncestor }
      if closing.sheetParent === window && window.firstResponder === opener {
        fatalError("Focus moved behind the closing dialog")
      }
      if retiring {
        // Keep the views alive across the queued dismissal callback.
        host.retireWindow()
        until("retire") { closing.sheetParent == nil && host.session == nil }
        host.routeSheets.settle(host)
        guard window.firstResponder !== opener else {
          fatalError("Retired host restored focus")
        }
      } else {
        until("focus return") { closing.sheetParent == nil && window.firstResponder === opener }
      }
    }
  }
}
