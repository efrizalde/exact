import UIKit

// The harness links Chrome without the rest of the text presenter.
func textWeight(_ value: UInt32) -> UIFont.Weight {
  value == 500 ? .medium : .bold
}

extension ChromeBarItemsMain {
  static func checkTitles(_ session: SessionView, _ bar: UINavigationBar, _ item: UINavigationItem)
  {
    guard let snap = session.snapshot else { fatalError() }
    let original = bar.standardAppearance.titleTextAttributes[.font] as? UIFont
    let edge = UINavigationBarAppearance()
    edge.backgroundEffect = UIBlurEffect(style: .systemMaterial)
    bar.scrollEdgeAppearance = edge
    let medium = UIFont.systemFont(
      ofSize: UIFont.preferredFont(forTextStyle: .headline, compatibleWith: bar.traitCollection)
        .pointSize,
      weight: .medium)
    snap.subtitles[31] = "  Current\nrun "
    snap.chromes[20]?.title_weight = 500
    snap.chromes[20]?.subtitle = 31
    session.applyNavigationChrome(changed: true, coverage: [])
    if #available(iOS 26, *) {
      print("CHROME_NATIVE_SUBTITLE")
      check(item.subtitle == "Current run", "missing native subtitle")
      snap.subtitles[31] = "Build\u{a0}7"
      session.refreshChromeTitles([32])
      check(item.subtitle == "Current run", "unrelated text changed subtitle")
      session.refreshChromeTitles([31])
      check(item.subtitle == "Build\u{a0}7", "subtitle update lost nonbreaking space")
    }
    for a in [
      item.standardAppearance, item.compactAppearance, item.scrollEdgeAppearance,
      item.compactScrollEdgeAppearance,
    ] {
      check(a?.titleTextAttributes[.font] as? UIFont == medium, "inline heading lost its weight")
    }
    check(
      item.scrollEdgeAppearance?.backgroundEffect != nil, "styled title lost the bar's material")
    check(
      bar.standardAppearance.titleTextAttributes[.font] as? UIFont == original,
      "one route styled the whole bar")
    // The destination has no parent when UIKit first reads the item.
    let pending = UIViewController()
    let pendingChrome = session.projectChromeTitle(pending, 20, in: snap, on: bar)
    let pendingItem = pending.navigationItem
    check(pending.title == "Detail", "push began without its heading")
    check(
      pendingItem.scrollEdgeAppearance?.backgroundEffect != nil,
      "unattached item lost the destination bar's material")
    check(
      pendingItem.standardAppearance?.titleTextAttributes[.font] as? UIFont == medium,
      "push began without its heading weight")
    if #available(iOS 26, *) {
      check(pendingItem.subtitle == "Build\u{a0}7", "push began without its subtitle")
    }
    let prePush = UIViewController()
    let prePushSnap = Snapshot()
    prePushSnap.kids[91] = [92]
    prePushSnap.chromes[90] = ExactSceneChrome(
      node: 90, bar: 1, mode: 1, large: 0, scroll: 0, header: 91)
    prePushSnap.chromeItems[92] = ExactSceneChromeItem(
      node: 92, route: 90, header: 91, ordinal: 0, flags: 1)
    prePushSnap.store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | 92] = "4:Save0:0:"
    let prePushSession = SessionView(frame: .zero)
    prePushSession.snapshot = prePushSnap
    let preBar = prePushSession.projectChromeTitle(prePush, 90, in: prePushSnap, on: bar)
    prePushSession.applyChromeBarItems(prePush, routeNode: 90, chrome: preBar, in: prePushSnap)
    check(
      prePush.navigationItem.rightBarButtonItems?.first?.title == "Save",
      "push began without its bar items")
    _ = pendingChrome
    let previous = item.standardAppearance
    session.applyNavigationChrome(changed: true, coverage: [])
    check(item.standardAppearance === previous, "an unchanged title rewrote its appearance")
    snap.chromes[20]?.mode = 2
    snap.chromes[20]?.large = 1
    snap.chromes[20]?.title_weight = 700
    session.applyNavigationChrome(changed: true, coverage: [])
    let key = (UInt64(SceneTable.chrome.rawValue) << 32) | 20
    for blank in ["", "\u{00A0}", "   ", "\u{200B}"] {
      snap.store.texts[key] = blank
      session.applyNavigationChrome(changed: true, coverage: [])
      check(
        session.controllers[2]?.title == "",
        "a blank title must stay empty for accessibility")
      if #available(iOS 26, *) {
        check(
          item.largeTitle == (blank.isEmpty ? nil : blank),
          "reserve the blank large title line")
      }
    }
    // Transition directly from a non-empty blank large title to inline mode.
    snap.chromes[20]?.large = 0
    session.applyNavigationChrome(changed: true, coverage: [])
    if #available(iOS 26, *) {
      check(item.largeTitle == nil, "clearing large title must drop blank largeTitle")
    }
    // Restore a non-empty blank large title, then transition directly to a visible large title.
    snap.chromes[20]?.large = 1
    snap.store.texts[key] = "\u{00A0}"
    session.applyNavigationChrome(changed: true, coverage: [])
    if #available(iOS 26, *) {
      check(
        item.largeTitle == "\u{00A0}", "restoring blank large title must keep nonbreaking space")
    }
    snap.store.texts[key] = "Detail"
    session.applyNavigationChrome(changed: true, coverage: [])
    check(session.controllers[2]?.title == "Detail", "restore native title fallback")
    if #available(iOS 26, *) {
      check(item.largeTitle == nil, "restore native title fallback")
    }
    if #available(iOS 27.1, *) {
      guard let owner = session.controllers[2] else {
        check(false, "missing route owner for arrangement blank title check")
        return
      }
      let arr = ArrangementBar()
      let largeSettings = try! JSONDecoder().decode(
        ArrangementSettings.self,
        from: Data("{\"pane-layout\":\"horizontal\",\"title-display\":\"large\"}".utf8))
      let inlineSettings = try! JSONDecoder().decode(
        ArrangementSettings.self,
        from: Data("{\"pane-layout\":\"horizontal\",\"title-display\":\"inline\"}".utf8))
      snap.chromes[20]?.large = 0
      snap.store.texts[key] = "\u{00A0}"
      session.applyNavigationChrome(changed: true, coverage: [])
      check(
        owner.title == "" && item.largeTitle == nil, "inline blank must start with nil largeTitle")
      arr.apply(largeSettings, to: owner, primary: nil, secondary: nil)
      syncBlankLargeTitle(session, owner, 20)
      check(
        owner.title == "" && item.largeTitle == "\u{00A0}",
        "arrangement large mode must reserve blank largeTitle")
      arr.apply(inlineSettings, to: owner, primary: nil, secondary: nil)
      syncBlankLargeTitle(session, owner, 20)
      check(
        owner.title == "" && item.largeTitle == nil,
        "arrangement inline mode must clear blank largeTitle")
      arr.apply(largeSettings, to: owner, primary: nil, secondary: nil)
      syncBlankLargeTitle(session, owner, 20)
      check(
        owner.title == "" && item.largeTitle == "\u{00A0}",
        "arrangement large mode restore must reserve blank largeTitle")
      arr.release(owner)
      syncBlankLargeTitle(session, owner, 20)
      check(
        owner.title == "" && item.largeTitle == nil,
        "arrangement release must restore nil largeTitle")
      snap.store.texts[key] = "Detail"
    } else {
      print("CHROME_ARRANGEMENT_REQUIRES_IOS_27_1")
    }
    let large = UIFont.systemFont(
      ofSize: UIFont.preferredFont(forTextStyle: .largeTitle, compatibleWith: bar.traitCollection)
        .pointSize,
      weight: .bold)
    check(
      item.scrollEdgeAppearance?.largeTitleTextAttributes[.font] as? UIFont == large,
      "transparent edge lost large title weight")
    check(
      item.scrollEdgeAppearance?.backgroundEffect == nil, "styled edge stopped being transparent")
    snap.chromes[20]?.mode = 0
    snap.chromes[20]?.large = 0
    snap.chromes[20]?.title_weight = 0
    snap.chromes[20]?.subtitle = 0
    session.applyNavigationChrome(changed: true, coverage: [])
    if #available(iOS 26, *) { check(item.subtitle == nil, "old subtitle survived removal") }
    check(
      item.standardAppearance == nil && item.compactAppearance == nil
        && item.scrollEdgeAppearance == nil && item.compactScrollEdgeAppearance == nil,
      "clearing heading weight kept a styled appearance")
  }
}
