class LabelScaleWindow: NSWindow {
  var testScale: CGFloat = 2
  override var backingScaleFactor: CGFloat { testScale }
}

extension ExactMacAppDelegate {
  #if TEST_WORKER_ENGINE
    private func checkPreviewMeasurements() {
      let done = DispatchSemaphore(value: 0)
      DispatchQueue.global(qos: .userInitiated).async {
        defer { done.signal() }
        let worker = WorkerCoreTextMeasurer()
        var run = ExactSceneMeasureRun()
        run.style.size = 13
        run.style.weight = 400
        var paragraph = ExactSceneMeasureParagraph()
        paragraph.clamp = 2
        paragraph.strut.line_height_set = 1
        paragraph.strut.line_height = 16
        func measure(_ i: Int, _ bytes: Int) -> ExactSceneMetrics {
          autoreleasepool {
            var preview = [UInt8](repeating: 65, count: bytes)
            for j in stride(from: 5, to: bytes, by: 6) { preview[j] = 32 }
            preview[bytes - 2] = 65 + UInt8(i / 26)
            preview[bytes - 1] = 65 + UInt8(i % 26)
            run.text_count = UInt32(bytes)
            return withUnsafePointer(to: &run) { ptr in
              preview.withUnsafeBufferPointer {
                worker.measure(.init(start: ptr, count: 1), paragraph, $0, 320)
              }
            }
          }
        }
        func liveBytes() -> Int {
          var stats = malloc_statistics_t()
          malloc_zone_statistics(nil, &stats)
          return Int(stats.size_in_use)
        }
        // Only the hidden suffix varies. Warm the fonts and allocator before sampling.
        let first = measure(0, 16_384)
        precondition(first.width > 0 && first.height == 32)
        let before = liveBytes()
        for i in 1...544 {
          let value = measure(i, i <= 512 ? 16_384 : 131_072)
          precondition(value.width == first.width && value.height == first.height)
          precondition(value.baseline == first.baseline)
        }
        withExtendedLifetime(worker) {
          let growth = liveBytes() - before
          if growth >= 4 * 1024 * 1024 {
            fatalError("long previews left \(growth) extra live bytes")
          }
        }
      }
      done.wait()
    }
  #endif

  @MainActor private func checkLabelMeasurements() {
    #if TEST_WORKER_ENGINE
      let worker = WorkerCoreTextMeasurer()
    #endif
    let offer: CGFloat = 93.5
    let font = NSFont.systemFont(ofSize: 13)
    let subject = "Hello Review the next release with the team."
    let body = String(repeating: "Review 日本語 and العربية. ", count: 4) + subject
    let paragraph = NSAttributedString(string: body, attributes: [.font: font])
    for clamp in [0, 2] {
      guard
        case .frame(let wrapped) = macTextFit(
          paragraph, width: offer, clamp: clamp, lineHeight: 16)
      else { fatalError("discarded the wrapped paragraph after the fit check") }
      precondition(CTFrameGetStringRange(wrapped).length == paragraph.length)
    }
    for (text, clamp, mode): (String, Int, SceneKernelWhiteSpace) in [
      (body, 0, .normal), (body, 2, .normal), (body, 0, .nowrap),
      (subject + "\nOK", 0, .pre), (subject, 0, .nowrap),
      ("العنوان " + subject, 0, .normal), (subject, 0, .normal),
      ("٠١٢\n日本語\nHello", 0, .preline), ("One\tTwo\tThree\nOK", 0, .prewrap),
      (subject + "\nOK", 0, .prewrap), (subject + "\nOK", 2, .pre),
      (subject, 1, .preline), ("Hello", 1, .preline), ("العنوان " + subject, 1, .preline),
      (subject + subject + " العنوان", 1, .preline),
      ("١٢٣\nمتابعة\n" + subject, 2, .preline), ("日本語\n" + subject, 2, .preline),
      ("Hello\n" + subject, 1, .preline), (subject + "\n日本語", 2, .preline),
    ] {
      let unwrapped = mode == .pre || mode == .nowrap
      for spacing: CGFloat in [0, 0.25] {
        let bytes = Array(text.utf8)
        var run = ExactSceneMeasureRun()
        run.style.size = 13
        run.style.weight = 400
        run.style.spacing = Float(spacing)
        run.text_count = UInt32(bytes.count)
        var para = ExactSceneMeasureParagraph()
        para.clamp = UInt32(clamp)
        para.whitespace = mode.rawValue
        var attrs: [NSAttributedString.Key: Any] = [.font: font]
        if spacing != 0 { attrs[.kern] = spacing }
        if unwrapped {
          let style = NSMutableParagraphStyle()
          style.lineBreakMode = .byClipping
          attrs[.paragraphStyle] = style
        }
        let label = NSAttributedString(string: text, attributes: attrs)
        let path = CGPath(rect: CGRect(x: 0, y: 0, width: offer, height: 500), transform: nil)
        let frame = CTFramesetterCreateFrame(
          CTFramesetterCreateWithAttributedString(label),
          CFRange(location: 0, length: 0), path, nil)
        let lines = CTFrameGetLines(frame) as! [CTLine]
        for height: CGFloat in [0, 16] {
          para.strut.line_height_set = height == 0 ? 0 : 1
          para.strut.line_height = Float(height)
          var w: CGFloat = 0
          var h: CGFloat = 0
          var baseline: CGFloat = 0
          for (i, line) in lines.prefix(clamp == 0 ? lines.count : clamp).enumerated() {
            var a: CGFloat = 0
            var d: CGFloat = 0
            var l: CGFloat = 0
            w = max(w, CGFloat(CTLineGetTypographicBounds(line, &a, &d, &l)))
            h += height > 0 ? height : ceil(a + d + l)
            if i == 0 { baseline = a + (height > 0 ? (height - a - d) / 2 : 0) }
          }
          if clamp == 1 && !text.contains("\n") {
            let line = CTLineCreateWithAttributedString(label)
            w = min(offer, CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)))
          }
          let expected = [Float(unwrapped ? w : min(w, offer)), Float(h), Float(baseline)]
          bytes.withUnsafeBufferPointer { buffer in
            withUnsafePointer(to: &run) { r in
              #if TEST_WORKER_ENGINE
                let runs = UnsafeBufferPointer(start: r, count: 1)
                _ = worker.measure(runs, para, buffer, .infinity)
                let measured = worker.measure(runs, para, buffer, Float(offer))
              #else
                var measured = ExactSceneMetrics()
                measureStyledTextMac(
                  r, 1, &para, buffer.baseAddress, buffer.count, Float(offer), &measured)
              #endif
              let actual = [measured.width, measured.height, measured.baseline]
              if actual != expected {
                fatalError("\(text) clamp \(clamp) measured \(actual), expected \(expected)")
              }
            }
          }
        }
      }
    }
  }

  private func checkUpdateFonts() {
    var lookups = 0
    func lookup(
      _ size: CGFloat, _ weight: UInt32, _ slant: UInt32, _ numeric: UInt32, _ family: UInt32
    )
      -> NSFont
    {
      lookups += 1
      return resolveMacFont(
        size: size, weight: weight, slant: slant, numeric: numeric, family: family)
    }
    var fonts = MacUpdateFonts()
    func face(
      _ size: CGFloat = 13, _ weight: UInt32 = 400, _ slant: UInt32 = 0,
      _ numeric: UInt32 = 0, _ family: UInt32 = 0
    ) -> NSFont {
      fonts.resolve(
        size: size, weight: weight, slant: slant, numeric: numeric, family: family,
        using: lookup)
    }
    let first = face()
    for _ in 0..<24 {
      _ = face(14)
      _ = face(13, 425)
      _ = face(13, 400, 1)
      _ = face(13, 400, 0, 1)
      _ = face(13, 400, 0, 0, 6)
      precondition(face() === first)
    }
    precondition(lookups == 6, "resolved \(lookups) faces for six distinct styles")
    _ = face(15)
    _ = face(16)
    _ = face(17)
    _ = face(17)
    precondition(lookups == 10, "cached more than eight faces")
    precondition(face() === first && lookups == 10)
    fonts = MacUpdateFonts()
    _ = face()
    precondition(lookups == 11, "retained a font after the update")
  }

  @MainActor private func checkInheritedInk(_ text: SceneTextView, _ icon: SceneVectorView) {
    let row = text.superview!
    let bar = icon.superview!
    let original = (row.appearance, bar.appearance)
    defer { (row.appearance, bar.appearance) = original }
    let shape = icon.layer!.sublayers!.first!.sublayers!.compactMap { $0 as? CAShapeLayer }.first!
    var failures: [String] = []
    for name: NSAppearance.Name in [
      .aqua, .vibrantLight, .accessibilityHighContrastVibrantLight, .accessibilityHighContrastAqua,
      .darkAqua, .vibrantDark, .accessibilityHighContrastVibrantDark,
      .accessibilityHighContrastDarkAqua,
    ] {
      let drawing = NSAppearance(named: name)!
      row.appearance = drawing
      bar.appearance = drawing
      text.updateLayer()
      icon.repaint()
      let image = text.layer!.contents! as! CGImage
      let bytes = image.dataProvider!.data! as Data
      let peak = stride(from: 3, to: bytes.count, by: 4).map { bytes[$0] }.max()!
      drawing.performAsCurrentDrawingAppearance {
        let expected = NSColor.labelColor.cgColor
        if abs(CGFloat(peak) - expected.alpha * 255) > 1 {
          failures.append("text \(name.rawValue) alpha \(peak) expected \(expected.alpha * 255)")
        }
        if shape.strokeColor != expected {
          failures.append(
            "vector \(name.rawValue) alpha \(shape.strokeColor!.alpha) expected \(expected.alpha)")
        }
      }
    }
    if !failures.isEmpty { fatalError(failures.joined(separator: ", ")) }
  }

  @MainActor func exerciseWindow() {
    checkUpdateFonts()
    checkLabelMeasurements()
    #if TEST_WORKER_ENGINE
      checkPreviewMeasurements()
    #endif
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing list") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    var top: CGFloat = 1
    func check(_ heavy: Bool, _ scale: CGFloat) {
      let deadline = Date().addingTimeInterval(10)
      while find("caption").flatMap({ host.snapshot?.text($0) }) != (heavy ? "Regular" : "Heavy") {
        if Date() > deadline { fatalError("font update timed out") }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
      window.layoutIfNeeded()
      guard let snapshot = host.snapshot, let bar = find("bar"), let title = find("title-0"),
        macCoreOffMain == expectsWorker
      else { fatalError("missing labels or worker") }
      guard let size = find("size"), let sized = host.views[size] as? SceneTextView,
        let sizeLabel = sized.label, sizeLabel.text == "Size",
        let face = sized.readerText(sizeLabel).attribute(.font, at: 0, effectiveRange: nil)
          as? NSFont,
        face.pointSize == (heavy ? 1 : 13)
      else {
        fatalError("Markdown lost its text across a zero font size")
      }
      for (name, prefix) in [("reply", ""), ("nested", "Prefix ")] {
        guard let reply = find(name), let view = host.views[reply] as? SceneTextView,
          let paragraph = view.label, paragraph.text == prefix + "Updated and Today"
        else { fatalError("Markdown reply lost its displayed text") }
        let attributed = view.readerText(paragraph)
        if !prefix.isEmpty {
          let ink =
            attributed.attribute(.foregroundColor, at: prefix.utf16.count, effectiveRange: nil)
            as? NSColor
          guard ink == packedNSColor(0xFF00_00FF) else {
            fatalError("Nested Markdown lost the leaf color")
          }
        }
        let bold =
          attributed.attribute(
            .font, at: prefix.utf16.count + (heavy ? 0 : 12), effectiveRange: nil) as! NSFont
        let code =
          attributed.attribute(
            .font, at: prefix.utf16.count + (heavy ? 12 : 0), effectiveRange: nil) as! NSFont
        guard bold.fontDescriptor.symbolicTraits.contains(.bold), code.isFixedPitch,
          abs(view.frame.width - attributed.size().width) < 2
        else {
          fatalError(
            "Markdown fonts or width differ: \(bold), \(code), \(view.frame.width), \(attributed.size().width)"
          )
        }
      }
      guard let format = find("format"), let changed = host.views[format] as? SceneTextView,
        let line = changed.label, line.text == (heavy ? "📌 **Up**" : "📌 Up")
      else { fatalError("Changing markup lost the source or ignored nowrap") }
      let styled = changed.readerText(line)
      let word = styled.attribute(.font, at: 3, effectiveRange: nil) as! NSFont
      guard word.fontDescriptor.symbolicTraits.contains(.bold) == !heavy,
        abs(changed.frame.width - styled.size().width) < 2
      else { fatalError("Changing markup left stale font runs or width") }
      guard let summary = find("summary"),
        let text = host.views[summary] as? SceneTextView, let label = text.label
      else { fatalError("missing inline paragraph") }
      let expected = heavy ? "Subject  Notes" : "Subject  Draft"
      guard text.accessibilityLabel() == expected else {
        fatalError("inline label [\(label.text)] expected [\(expected)]")
      }
      let shown = text.readerText(label)
      let lead = shown.attribute(.font, at: 0, effectiveRange: nil) as! NSFont
      let rest = shown.attribute(.font, at: 9, effectiveRange: nil) as! NSFont
      var problems: [String] = []
      if lead.fontName == rest.fontName || lead.pointSize != 13 || rest.pointSize != 13 {
        problems.append("incorrect inline faces \(lead) \(rest)")
      }
      func checkInk(_ view: SceneTextView, green: Bool) {
        view.updateLayer()
        guard let contents = view.layer?.contents else {
          problems.append("missing pixels for \(view.label!.text) in \(view.frame)")
          return
        }
        let image = contents as! CGImage
        let bytes = image.dataProvider!.data! as Data
        var red = false
        var secondary = false
        for i in stride(from: 0, to: bytes.count, by: 4) where bytes[i + 3] > 100 {
          if bytes[i + 2] > bytes[i + 1] && bytes[i + 2] > bytes[i] { red = true }
          if bytes[green ? i + 1 : i] > bytes[i + 2]
            && bytes[green ? i + 1 : i] > bytes[green ? i : i + 1]
          {
            secondary = true
          }
        }
        if !red || !secondary {
          problems.append("missing run ink \(red) \(secondary) in \(view.label!.text)")
        }
      }
      let cached = host.views[find("inline-0")!] as! SceneTextView
      for dark in [false, true, false] {
        cached.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        checkInk(cached, green: dark)
      }
      cached.appearance = nil
      func truncated(_ name: String) -> Data {
        let view = host.views[find(name)!] as! SceneTextView
        checkInk(view, green: false)
        let image = view.layer!.contents! as! CGImage
        return image.dataProvider!.data! as Data
      }
      let reference = truncated("tall")
      for name in ["compact", "distant"] where truncated(name) != reference {
        problems.append("\(name) moved the truncated inline text at \(scale)x")
      }
      let afterBreak = host.views[find("break")!] as! SceneTextView
      guard afterBreak.accessibilityLabel()?.contains("\nLater") == true else {
        fatalError("missing hard break before the large run")
      }
      checkInk(afterBreak, green: false)
      checkInk(text, green: false)
      checkInk(host.views[find("short")!] as! SceneTextView, green: heavy)
      for (name, expected) in [("summary", expected), ("normal", "One two"), ("single", "  Solo")] {
        let view = host.views[find(name)!] as! SceneTextView
        if view.accessibilityLabel() != expected { problems.append("wrong content for \(name)") }
        let line = CTLineCreateWithAttributedString(view.readerText(view.label!))
        let advance = CTLineGetTypographicBounds(line, nil, nil, nil)
        let width = ceil(advance * scale) / scale
        if view.frame.width != width {
          problems.append("\(name) measured \(view.frame.width) expected \(width)")
        }
      }
      if !problems.isEmpty { fatalError(problems.joined(separator: ", ")) }
      guard let chip = host.views[find("chip")!], let edge = host.views[find("edge")!],
        chip.superview === host.views[find("panel")!]
      else { fatalError("missing nested button") }
      let button = chip.convert(chip.bounds, to: host)
      let divider = edge.convert(edge.bounds, to: host)
      let start: CGFloat = heavy ? 4.5 : 4.25
      func pixel(_ value: CGFloat) -> CGFloat { (value * scale).rounded() / scale }
      guard button.minX == pixel(start), button.maxX == pixel(start + 40.25),
        button.maxX == divider.minX, divider.width == 1, button.minY == pixel(top + 3.25)
      else {
        fatalError(
          "nested button at \(scale)x moved=\(heavy) has frame \(button) with divider at \(divider.minX), offset \(top)"
        )
      }
      let icon = host.views[find("plus")!] as! SceneVectorView
      icon.displayIfNeeded()
      guard
        let shape = icon.layer?.sublayers?.first?.sublayers?.compactMap({ $0 as? CAShapeLayer })
          .first
      else { fatalError("missing vector shape") }
      guard shape.contentsScale == scale else {
        fatalError("vector drawn at \(shape.contentsScale)x for \(scale)x")
      }
      guard let symbol = host.views[find("star")!] as? SceneImageView,
        let bitmap = symbol.currentImage, bitmap.width == Int(scale * 24),
        bitmap.height == bitmap.width
      else { fatalError("wrong symbol resolution at \(scale)x") }
      let labels = snapshot.children(bar)
      precondition(labels.count == 24)
      let available: CGFloat = heavy ? 357 : 2200
      precondition(snapshot.node(bar)?.frame.width == available)
      var x: CGFloat = 0
      var last: CGRect?
      var mismatches = 0
      for id in labels + [title] {
        guard let node = snapshot.node(id), let text = host.views[id] as? SceneTextView,
          let label = text.label
        else { fatalError("missing label") }
        let expected =
          id == title
          ? resolveMacFont(size: 22, weight: heavy ? 501 : 502, slant: 1, numeric: 0)
          : resolveMacFont(size: 13, weight: heavy ? 650 : 425, slant: 0, numeric: 0)
        precondition(label.font.fontName == expected.fontName)
        let line = CTLineCreateWithAttributedString(
          NSAttributedString(string: label.text, attributes: [.font: label.font]))
        let width = ceil(CTLineGetTypographicBounds(line, nil, nil, nil) * scale) / scale
        if node.frame.width != width || text.frame.width != width { mismatches += 1 }
        if id != title {
          if let last {
            if x + width > available {
              guard node.frame.minY >= last.maxY else { fatalError("overlapping rows") }
              x = 0
            } else if node.frame.minY != last.minY {
              fatalError("wrapped before the edge")
            }
          }
          if node.frame.minX != x || node.frame.maxX > available { mismatches += 1 }
          x += width + 5
          last = node.frame
        }
      }
      if mismatches > 0 {
        fatalError(
          "\(mismatches) mismatched widths or origins, final edge \(snapshot.node(labels.last!)!.frame.maxX) vs \(x - 5)"
        )
      }
    }
    check(false, 2)
    for offset: CGFloat in [1.25, 2.25] {
      top = offset
      let before = host.snapshot!.header.revision
      precondition(host.performAccessiblePress(find("chip")!))
      let deadline = Date().addingTimeInterval(5)
      while host.snapshot!.header.revision == before && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
      check(false, 2)
    }
    checkInheritedInk(
      host.views[find("title-0")!] as! SceneTextView, host.views[find("plus")!] as! SceneVectorView)
    let size = host.bounds.size
    func move(_ scale: CGFloat, _ heavy: Bool) {
      let before = host.snapshot!.header.revision
      window.testScale = scale
      for name in ["plus", "star"] {
        host.views[find(name)!]!.viewDidChangeBackingProperties()
      }
      host.viewDidChangeBackingProperties()
      let deadline = Date().addingTimeInterval(5)
      while host.snapshot!.header.revision == before && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
      precondition(size == host.bounds.size)
      check(heavy, scale)
    }
    move(1, false)
    move(2, false)
    precondition(host.performAccessiblePress(find("switch")!))
    check(true, 2)
    move(1, true)
    move(2, true)
    move(1, true)
    precondition(host.performAccessiblePress(find("switch")!))
    check(false, 1)
    precondition(host.performAccessiblePress(find("switch")!))
    check(true, 1)
  }
}
