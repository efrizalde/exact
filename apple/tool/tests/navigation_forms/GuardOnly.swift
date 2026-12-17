extension Observe {
  @MainActor
  func testGuardOnlyPublications() async throws {
    let settings: Settings = try await control("config")
    let guarded = settings.profiles.filter { $0.name.hasPrefix("guard-only-") }
    guard !guarded.isEmpty else { return }
    guard let stockProfile = settings.profiles.first(where: { $0.name == "stock-back" }) else {
      throw Finding(code: "stock-setup", description: "The plain UIKit product is missing")
    }
    let stock: (milliseconds: Double, travel: Double)
    do {
      let app = XCUIApplication(bundleIdentifier: stockProfile.identifier)
      app.launch()
      defer { app.terminate() }
      try press(app, "Open detail", "stock-setup")
      try visible(app.staticTexts["Detail calls 0"], "stock-setup", "Detail did not mount")
      stock = try popMotion(try await recordBack { try tapNativeBack(app) })
      try visible(
        app.staticTexts["Home calls 0"], "stock-back", "Plain Back did not return to Home")
      print("NAVIGATION FORMS GUARD STOCK: UINavigationController \(stock)")
    }
    for profile in guarded {
      let seeds = [
        "guard-only-premature-pop": ("pops-before-back-guard", "premature-pop"),
        "guard-only-swipe": ("allows-guarded-swipe", "guarded-swipe"),
        "guard-only-no-animation": ("skips-guarded-pop-animation", "pop-animation"),
        "guard-only-stale-action": ("keeps-back-action", "stale-back-action"),
      ]
      let app = XCUIApplication(bundleIdentifier: profile.identifier)
      let (seed, expected) = seeds[profile.name] ?? ("", "")
      app.launchArguments = ["--applier-seed", seed]
      app.launch()
      defer { app.terminate() }
      do {
        try press(app, "Open detail", "open-detail")
        try visible(app.staticTexts["Detail calls 0"], "open-detail", "Detail did not mount")
        swipeNativeBack(app)
        try require(
          app.staticTexts["Detail calls 0"].isHittable, "guarded-swipe",
          "The edge swipe left Detail or invoked authored Back")

        let refused = try await recordBack { try tapNativeBack(app) }
        try require(
          refused.first.map { $0[1] > 0.85 } == true, "pop-start", "No Detail frame before Back")
        try require(
          refused.allSatisfy { $0[2] <= 0.10 }, "premature-pop",
          "Back exposed Home before the authored handler allowed it")
        try visible(
          app.staticTexts["Detail calls 1"], "refused-back", "Authored Back did not run and stay")

        try press(app, "Allow Back", "allow-back")
        try visible(app.staticTexts["Allowed"], "allow-back", "Detail did not allow Back")
        let allowed = try popMotion(try await recordBack { try tapNativeBack(app) })
        try visible(
          app.staticTexts["Home calls 2"], "allowed-back",
          "Authored Back did not run before arriving at Home")

        try press(app, "Open detail", "clear-setup")
        try press(app, "Clear guard", "clear-setup")
        try visible(
          app.staticTexts["Guard cleared"], "clear-setup", "Detail did not clear the guard")
        swipeNativeBack(app)
        try visible(
          app.staticTexts["Home calls 2"], "stale-back-action",
          "The cleared guard still blocked UIKit's edge swipe")

        try press(app, "Open detail", "clear-setup")
        try visible(app.staticTexts["Detail calls 2"], "clear-setup", "Detail did not remount")
        let clearedFrames = try await recordBack { try tapNativeBack(app) }
        try visible(
          app.staticTexts["Home calls 2"], "cleared-back", "Back ran the cleared handler")
        let cleared = try popMotion(clearedFrames)
        for motion in [allowed, cleared] {
          try require(
            abs(motion.milliseconds - stock.milliseconds) <= max(80, stock.milliseconds * 0.25)
              && abs(motion.travel - stock.travel) <= 0.10,
            "pop-animation", "Slide \(motion) differs from stock \(stock)")
        }
        try press(app, "Open hidden", "hidden-setup")
        try visible(app.staticTexts["Hidden detail"], "hidden-setup", "Hidden detail did not mount")
        try require(
          !app.navigationBars.firstMatch.isHittable, "hidden-setup", "Bar remained visible")
        swipeNativeBack(app)
        try visible(
          app.staticTexts["Home calls 2"], "hidden-back", "Hidden bar blocked the edge swipe")
        if #available(iOS 26.0, *) {
          try press(app, "Open hidden", "retry-setup")
          try checkHiddenRetry(app)
          try visible(
            app.staticTexts["Home calls 2"], "hidden-retry", "The second swipe did not pop")
        }
        try require(seed.isEmpty, "escaped-seed", seed)
        print(
          "NAVIGATION FORMS GUARD ONLY \(profile.name): GuardedNavigationController, edge swipe stayed, refused Back stayed for \(refused.count) frames, allowed \(allowed), cleared \(cleared), stock \(stock)"
        )
      } catch let finding as Finding where finding.code == expected {
        if seed == "keeps-back-action" {
          try visible(
            app.staticTexts["Detail calls 2"], expected, "The seed did not leave Detail mounted")
        }
        print("NAVIGATION FORMS GUARD ONLY \(profile.name): seed \(seed) refused: \(finding)")
      } catch {
        XCTFail("\(profile.name): \(error)")
      }
    }
  }

  @MainActor
  private func checkHiddenRetry(_ app: XCUIApplication) throws {
    let detail = app.staticTexts["Hidden detail"]
    try visible(detail, "retry-setup", "Hidden detail did not mount")
    // The application and the open window can have different orientations.
    let window = app.windows.firstMatch
    func point(_ x: CGFloat, _ y: CGFloat) -> XCUICoordinate {
      window.coordinate(withNormalizedOffset: CGVector(dx: x, dy: y))
    }
    point(0.26, 0.48).press(
      forDuration: 0.05, thenDragTo: point(0.38, 0.48), withVelocity: 180, thenHoldForDuration: 0.5)
    try visible(detail, "hidden-cancel", "A short swipe closed the page")
    point(0.4, 0.72).press(forDuration: 0.05, thenDragTo: point(0.4, 0.2))
    point(0.7, 0.4).press(forDuration: 0.05, thenDragTo: point(0.25, 0.4))
    app.buttons["Check tap"].tap()
    try visible(app.staticTexts["Tap received"], "hidden-tap", "The page lost the next tap")
    point(0.2, 0.48).press(
      forDuration: 0.05, thenDragTo: point(0.86, 0.48), withVelocity: 1340, thenHoldForDuration: 0)
  }
}
