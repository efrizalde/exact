extension FoldHostProbeMain {
  // The phone can show every card in landscape without any side inset.
  static func compactStrip() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 375, height: 667))
    host.snapshot?.header.revision = 9
    let parent = UIScrollView(frame: host.bounds)
    let strip = ResizingStrip(frame: CGRect(x: 0, y: 0, width: 375, height: 140))
    host.addSubview(parent)
    parent.addSubview(strip)
    strip.contentSize = CGSize(width: 658, height: 140)
    host.views[12] = parent
    host.views[11] = strip
    host.locateScrollInset(12, under: host)
    host.locateScrollInset(11, under: parent)
    host.applyReportedInsets()
    func resize(_ width: CGFloat, _ expected: CGFloat) {
      strip.frame = strip.stripFrame(CGRect(x: 0, y: 0, width: width, height: 140))
      host.applyReportedInsets()
      let x = strip.contentOffset.x
      check(x == expected, "compact gallery at width \(width) expected \(expected), got \(x)")
      let writes = strip.originWrites
      host.applyReportedInsets()
      check(strip.originWrites == writes, "idle compact gallery moved")
    }
    for start in [CGFloat(0), 54, 283] {
      strip.contentOffset.x = start
      resize(667, 0)
      resize(648, min(10, start))
      resize(375, start)
    }
    // Without overflow the scene measures the last card without trailing padding.
    for width in [CGFloat(658), 700] {
      strip.contentOffset.x = 54
      strip.frame = strip.stripFrame(CGRect(x: 0, y: 0, width: 667, height: 140))
      strip.contentSize.width = 644
      host.applyReportedInsets()
      host.applyReportedInsets()
      strip.contentSize.width = width
      resize(375, width == 658 ? 54 : 0)
    }
    strip.contentSize.width = 658
    strip.contentOffset.x = 54
    resize(648, 10)
    strip.contentOffset.x = 4
    resize(667, 0)
    resize(375, 4)
    strip.contentOffset.x = 283
    resize(350, 308)
    resize(375, 283)
  }
}
