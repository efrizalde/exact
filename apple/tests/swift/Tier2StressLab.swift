import CoreText
import Darwin
import UIKit

/// Interactive on-device Stress Lab & Head-to-Head Benchmark overlay for Tier-2 inline text
/// (`LLP 1186.003` D4, `LLP 1186.004`). Linked strictly on `tier2` products (`P9` zero bytes
/// elsewhere) and holds zero process-wide state (`P12`).
final class Tier2StressLabView: UIView, UIScrollViewDelegate {
  private enum Engine: Int {
    case exact = 0
    case apple = 1
  }

  private struct VisibleExactPara {
    let index: UInt32
    let y: CGFloat
    let height: CGFloat
    let lines: [GlyphTextView.DecodedLine]
  }

  private struct VisibleApplePara {
    let index: Int
    let y: CGFloat
    let height: CGFloat
    let rtl: Bool
    let lineHeight: CGFloat
    let ascent: CGFloat
    let ctLines: [CTLine]
  }

  private struct ApplePara {
    let typesetter: CTTypesetter
    let utf16Len: CFIndex
    let rtl: Bool
    let lineHeight: CGFloat
    let ascent: CGFloat
    var y: CGFloat = 0
    var height: CGFloat = 0
    var lineCount: Int = 0
  }

  private struct BenchResult: Decodable {
    let paras: Int
    let widths: Int
    let exactFirstUs: Double
    let exactWalkUs: Double
    let exactResizeUs: Double
    let exactTotalUs: Double
    let exactKeptBytes: Int
    let appleFirstUs: Double
    let appleWalkUs: Double
    let appleResizeUs: Double
    let appleTotalUs: Double
    let appleKeptBytes: Int
    let linesExact: Int
    let linesApple: Int
    let walkLinesExact: Int
    let walkLinesApple: Int
  }

  private static let samples: [(Bool, String, String)] = [
    (
      false, "EN",
      "Exact shapes every paragraph once through Core Text and reflows across widths in pure Rust with deterministic CSS line breaking and zero per-frame Core Text calls."
    ),
    (
      false, "EN",
      "When you drag the width slider or sweep at 60 to 120 Hz, layout walks every paragraph's compact PreparedCore prefix table while only visible viewport paragraphs materialize glyph runs."
    ),
    (
      false, "JA",
      "日本語の段落も禁則処理と約物の詰めを含めて、幅が変わるたびに再シェイプせず高速に折り返されます。長い文書でもスムーズに再配置できます。"
    ),
    (
      false, "ZH",
      "中文排版在改变容器宽度时无需重新塑形，只需在缓存的字形与断点表上执行线性折行，在移动设备上也能保持流畅帧率。"
    ),
    (
      false, "KO",
      "한국어 문단도 음절 경계와 단어 간격을 유지하면서 다양한 화면 너비에 맞춰 즉시 재배치됩니다. 긴 문서에서도 일정한 성능을 유지합니다."
    ),
    (
      true, "AR",
      "يدعم المحرك تشكيل النصوص العربية من اليمين إلى اليسار مع الحركات والروابط بدقة كاملة عند تغيير العرض دون إعادة التشكيل."
    ),
    (
      true, "HE",
      "טקסט בעברית מוצג מימין לשמאל עם סידור דו-כיווני מדויק גם כאשר משלבים מספרים ומילים באנגלית 2026 בכל רוחב עמודה."
    ),
    (
      false, "HI",
      "देवनागरी लिपि में संयुक्त अक्षर और मात्राएँ सही स्थान पर बैठती हैं और चौड़ाई बदलने पर तुरंत पुनः व्यवस्थित होती हैं।"
    ),
    (
      false, "TH",
      "ภาษาไทยไม่มีช่องว่างระหว่างคำแต่ระบบแบ่งคำตามพจนานุกรมและจัดบรรทัดได้อย่างถูกต้องในทุกความกว้างของหน้าจอ"
    ),
    (
      false, "BiDi",
      "Mixed bidirectional prose: Hello مرحبا שלום 世界 12345 — Emoji 🚀🎨📱 measured at 15pt across live widths without re-shaping."
    ),
    (
      false, "EN",
      "Incremental text layout separates width-independent shaping from width-dependent line breaking. Each paragraph keeps a compact immutable core instead of retaining full platform framesetters."
    ),
    (
      false, "EN",
      "Performance under real scrolling documents depends on measuring thousands of offscreen paragraphs quickly while painting only the ten or twelve paragraphs currently intersecting the screen."
    ),
  ]

  private static let paraCounts = [100, 500, 1500, 3000]
  private static let benchCounts = [90, 500, 1000]

  private weak var host: SessionView?

  // Top bar & tab containers
  private let topBar = UIView()
  private let tabControl = UISegmentedControl(items: ["Stress Lab", "Benchmark", "Contract"])
  private let stressContainer = UIView()
  private let benchContainer = UIScrollView()

  // Stress Lab controls
  private let engineControl = UISegmentedControl(items: ["exact-text", "Apple CoreText"])
  private let countControl = UISegmentedControl(items: ["100", "500", "1500", "3000"])
  private let modeButton = UIButton(type: .system)
  private let hudCard = UIView()
  private let fpsLabel = UILabel()
  private let statsLabel = UILabel()
  private let subStatsLabel = UILabel()
  private let budgetTrack = UIView()
  private let budgetFill = UIView()
  private let budgetMark = UIView()
  private let widthSlider = UISlider()
  private let widthLabel = UILabel()
  private let sweepButton = UIButton(type: .system)
  private let scrollView = UIScrollView()
  private let canvasView = StressCanvasView()

  // Stress state
  private var engine: Engine = .exact
  private var paraCount: Int = 1500
  private var emitAll: Bool = false
  private var currentWidth: CGFloat = 280
  private var sweeping: Bool = false
  private var displayLink: CADisplayLink?
  private var sweepPhase: Double = 0
  private var lastTick: CFTimeInterval = 0
  private var emaFps: Double = 60
  private var emaReflowMs: Double = 0
  private var lastPrepareMs: Double = 0
  private var lastKeptBytes: Int = 0
  private var lastTotalHeight: CGFloat = 0
  private var appleCorpus: [ApplePara] = []
  private var exactPreparedCount: Int = 0

  // Benchmark tab UI
  private let benchCountControl = UISegmentedControl(items: ["90 paras", "500 paras", "1000 paras"])
  private let benchRunButton = UIButton(type: .system)
  private let benchSpinner = UIActivityIndicatorView(style: .medium)
  private let benchCopyButton = UIButton(type: .system)
  private let benchDeviceLabel = UILabel()
  private let benchOutputLabel = UILabel()
  private let benchStack = UIStackView()
  private var lastBenchJson: String?
  private var benchRunning = false

  init(host: SessionView) {
    self.host = host
    super.init(frame: host.bounds)
    backgroundColor = .clear
    setupChrome()
    setupStressTab()
    setupBenchTab()
    selectTab(0)
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create Tier2StressLabView programmatically")
  }

  deinit {
    displayLink?.invalidate()
  }

  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    if tabControl.selectedSegmentIndex == 2 {
      if topBar.frame.contains(point) {
        return super.hitTest(point, with: event)
      }
      return nil
    }
    return super.hitTest(point, with: event)
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    let safeTop = safeAreaInsets.top
    let w = bounds.width
    let h = bounds.height
    guard w > 0, h > 0 else { return }

    let barH = safeTop + 46
    topBar.frame = CGRect(x: 0, y: 0, width: w, height: barH)
    tabControl.frame = CGRect(x: 12, y: safeTop + 6, width: w - 24, height: 32)

    let bodyFrame = CGRect(x: 0, y: barH, width: w, height: max(0, h - barH))
    stressContainer.frame = bodyFrame
    benchContainer.frame = bodyFrame

    layoutStressTab(width: w, height: bodyFrame.height)
    layoutBenchTab(width: w)

    let maxSliderW = max(200, min(355, w - 44))
    widthSlider.maximumValue = Float(maxSliderW)
    if currentWidth > maxSliderW {
      currentWidth = maxSliderW
      widthSlider.value = Float(currentWidth)
    }

    if exactPreparedCount == 0 && engine == .exact && host?.session != nil {
      prepareActiveCorpus()
      performReflow(updateEma: false)
    }
  }

  private func setupChrome() {
    topBar.backgroundColor = UIColor.systemBackground.withAlphaComponent(0.94)
    let sep = UIView()
    sep.backgroundColor = .separator
    sep.autoresizingMask = [.flexibleWidth, .flexibleTopMargin]
    sep.frame = CGRect(x: 0, y: topBar.bounds.height - 0.5, width: topBar.bounds.width, height: 0.5)
    topBar.addSubview(sep)

    tabControl.selectedSegmentIndex = 0
    tabControl.addTarget(self, action: #selector(tabChanged), for: .valueChanged)
    topBar.addSubview(tabControl)

    stressContainer.backgroundColor = .systemGroupedBackground
    benchContainer.backgroundColor = .systemGroupedBackground
    benchContainer.alwaysBounceHorizontal = false
    benchContainer.showsHorizontalScrollIndicator = false

    addSubview(stressContainer)
    addSubview(benchContainer)
    addSubview(topBar)
  }

  private func setupStressTab() {
    engineControl.selectedSegmentIndex = 0
    engineControl.selectedSegmentTintColor = .systemBlue
    engineControl.setTitleTextAttributes([.foregroundColor: UIColor.white], for: .selected)
    engineControl.addTarget(self, action: #selector(engineChanged), for: .valueChanged)
    stressContainer.addSubview(engineControl)

    countControl.selectedSegmentIndex = 2
    countControl.addTarget(self, action: #selector(countChanged), for: .valueChanged)
    stressContainer.addSubview(countControl)

    modeButton.setTitle("Mode: Doc", for: .normal)
    modeButton.titleLabel?.font = .monospacedSystemFont(ofSize: 12, weight: .semibold)
    modeButton.backgroundColor = .secondarySystemFill
    modeButton.layer.cornerRadius = 8
    modeButton.addTarget(self, action: #selector(toggleMode), for: .touchUpInside)
    stressContainer.addSubview(modeButton)

    hudCard.backgroundColor = UIColor(red: 0.10, green: 0.10, blue: 0.12, alpha: 1.0)
    hudCard.layer.cornerRadius = 12
    stressContainer.addSubview(hudCard)

    fpsLabel.font = .monospacedDigitSystemFont(ofSize: 22, weight: .bold)
    fpsLabel.textColor = .systemGreen
    fpsLabel.text = "60 FPS"
    hudCard.addSubview(fpsLabel)

    statsLabel.font = .monospacedDigitSystemFont(ofSize: 13, weight: .semibold)
    statsLabel.textColor = .white
    statsLabel.text = "Reflow: — ms"
    hudCard.addSubview(statsLabel)

    subStatsLabel.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular)
    subStatsLabel.textColor = UIColor(white: 0.72, alpha: 1)
    subStatsLabel.text = "Lines: — · Heap: —"
    hudCard.addSubview(subStatsLabel)

    budgetTrack.backgroundColor = UIColor(white: 0.24, alpha: 1)
    budgetTrack.layer.cornerRadius = 3
    budgetTrack.clipsToBounds = true
    hudCard.addSubview(budgetTrack)

    budgetFill.backgroundColor = .systemGreen
    budgetFill.layer.cornerRadius = 3
    budgetTrack.addSubview(budgetFill)

    budgetMark.backgroundColor = UIColor(white: 1.0, alpha: 0.85)
    budgetTrack.addSubview(budgetMark)

    widthSlider.minimumValue = 135
    widthSlider.maximumValue = 335
    widthSlider.value = Float(currentWidth)
    widthSlider.addTarget(self, action: #selector(sliderChanged), for: .valueChanged)
    stressContainer.addSubview(widthSlider)

    widthLabel.font = .monospacedDigitSystemFont(ofSize: 12, weight: .semibold)
    widthLabel.textColor = .secondaryLabel
    widthLabel.textAlignment = .right
    widthLabel.text = "280 pt"
    stressContainer.addSubview(widthLabel)

    sweepButton.setTitle("▶ Sweep", for: .normal)
    sweepButton.titleLabel?.font = .systemFont(ofSize: 13, weight: .bold)
    sweepButton.backgroundColor = .systemBlue
    sweepButton.setTitleColor(.white, for: .normal)
    sweepButton.layer.cornerRadius = 8
    sweepButton.addTarget(self, action: #selector(toggleSweep), for: .touchUpInside)
    stressContainer.addSubview(sweepButton)

    scrollView.backgroundColor = .systemGroupedBackground
    scrollView.alwaysBounceHorizontal = false
    scrollView.alwaysBounceVertical = true
    scrollView.showsHorizontalScrollIndicator = false
    scrollView.delegate = self
    stressContainer.addSubview(scrollView)

    canvasView.backgroundColor = .clear
    scrollView.addSubview(canvasView)
  }

  private func layoutStressTab(width w: CGFloat, height h: CGFloat) {
    let pad: CGFloat = 12
    let innerW = w - pad * 2
    var y: CGFloat = 8

    engineControl.frame = CGRect(x: pad, y: y, width: innerW, height: 30)
    y += 36

    let modeW: CGFloat = 88
    countControl.frame = CGRect(x: pad, y: y, width: innerW - modeW - 8, height: 28)
    modeButton.frame = CGRect(x: w - pad - modeW, y: y, width: modeW, height: 28)
    y += 34

    let hudH: CGFloat = 68
    hudCard.frame = CGRect(x: pad, y: y, width: innerW, height: hudH)
    fpsLabel.frame = CGRect(x: 12, y: 8, width: 96, height: 28)
    statsLabel.frame = CGRect(x: 110, y: 8, width: innerW - 122, height: 18)
    subStatsLabel.frame = CGRect(x: 110, y: 27, width: innerW - 122, height: 16)
    let trackW = innerW - 24
    budgetTrack.frame = CGRect(x: 12, y: 50, width: trackW, height: 8)
    budgetMark.frame = CGRect(x: trackW * 0.5, y: 0, width: 2, height: 8)
    y += hudH + 8

    let sweepW: CGFloat = 82
    let lblW: CGFloat = 48
    widthSlider.frame = CGRect(x: pad, y: y, width: innerW - sweepW - lblW - 14, height: 30)
    widthLabel.frame = CGRect(x: widthSlider.frame.maxX + 4, y: y, width: lblW, height: 30)
    sweepButton.frame = CGRect(x: w - pad - sweepW, y: y, width: sweepW, height: 30)
    y += 36

    let scrollH = max(80, h - y)
    scrollView.frame = CGRect(x: 0, y: y, width: w, height: scrollH)
    syncCanvasFrame()
  }

  private func syncCanvasFrame() {
    let svW = scrollView.bounds.width
    let svH = scrollView.bounds.height
    guard svW > 0, svH > 0 else { return }
    let contentH = max(svH, lastTotalHeight + 40)
    if abs(scrollView.contentSize.width - svW) > 0.5
      || abs(scrollView.contentSize.height - contentH) > 0.5
    {
      scrollView.contentSize = CGSize(width: svW, height: contentH)
    }
    let offY = max(0, min(scrollView.contentOffset.y, max(0, contentH - svH)))
    canvasView.frame = CGRect(x: 0, y: offY, width: svW, height: svH)
    canvasView.scrollOffsetY = offY
  }

  private func setupBenchTab() {
    benchCountControl.selectedSegmentIndex = 1
    benchContainer.addSubview(benchCountControl)

    benchRunButton.setTitle("Run Head-to-Head Benchmark", for: .normal)
    benchRunButton.titleLabel?.font = .systemFont(ofSize: 15, weight: .bold)
    benchRunButton.backgroundColor = .systemBlue
    benchRunButton.setTitleColor(.white, for: .normal)
    benchRunButton.layer.cornerRadius = 10
    benchRunButton.addTarget(self, action: #selector(runBenchmarkTapped), for: .touchUpInside)
    benchContainer.addSubview(benchRunButton)

    benchSpinner.hidesWhenStopped = true
    benchSpinner.color = .white
    benchRunButton.addSubview(benchSpinner)

    benchDeviceLabel.font = .monospacedSystemFont(ofSize: 11, weight: .medium)
    benchDeviceLabel.textColor = .secondaryLabel
    benchDeviceLabel.textAlignment = .center
    benchDeviceLabel.text = "\(Self.deviceModel()) · iOS \(UIDevice.current.systemVersion)"
    benchContainer.addSubview(benchDeviceLabel)

    benchStack.axis = .vertical
    benchStack.spacing = 10
    benchContainer.addSubview(benchStack)

    benchOutputLabel.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
    benchOutputLabel.textColor = .secondaryLabel
    benchOutputLabel.numberOfLines = 0
    benchOutputLabel.text =
      "Tap 'Run Head-to-Head Benchmark' to measure exact-text vs Apple CTTypesetter across 8 widths on this device's CPU & allocator."
    benchContainer.addSubview(benchOutputLabel)

    benchCopyButton.setTitle("Copy JSON Results", for: .normal)
    benchCopyButton.titleLabel?.font = .systemFont(ofSize: 14, weight: .semibold)
    benchCopyButton.backgroundColor = .secondarySystemFill
    benchCopyButton.layer.cornerRadius = 10
    benchCopyButton.isHidden = true
    benchCopyButton.addTarget(self, action: #selector(copyBenchJson), for: .touchUpInside)
    benchContainer.addSubview(benchCopyButton)
  }

  private func layoutBenchTab(width w: CGFloat) {
    let pad: CGFloat = 14
    let innerW = w - pad * 2
    var y: CGFloat = 14

    benchCountControl.frame = CGRect(x: pad, y: y, width: innerW, height: 32)
    y += 42

    benchRunButton.frame = CGRect(x: pad, y: y, width: innerW, height: 44)
    benchSpinner.center = CGPoint(x: innerW - 24, y: 22)
    y += 52

    benchDeviceLabel.frame = CGRect(x: pad, y: y, width: innerW, height: 18)
    y += 24

    let stackSize = benchStack.systemLayoutSizeFitting(
      CGSize(width: innerW, height: UIView.layoutFittingCompressedSize.height),
      withHorizontalFittingPriority: .required,
      verticalFittingPriority: .fittingSizeLevel
    )
    benchStack.frame = CGRect(x: pad, y: y, width: innerW, height: stackSize.height)
    y += stackSize.height + (stackSize.height > 0 ? 14 : 0)

    if !benchCopyButton.isHidden {
      benchCopyButton.frame = CGRect(x: pad, y: y, width: innerW, height: 40)
      y += 50
    }

    let outH = benchOutputLabel.sizeThatFits(CGSize(width: innerW, height: 400)).height
    benchOutputLabel.frame = CGRect(x: pad, y: y, width: innerW, height: outH)
    y += outH + 28

    benchContainer.contentSize = CGSize(width: w, height: max(benchContainer.bounds.height, y))
  }

  @objc private func tabChanged() {
    selectTab(tabControl.selectedSegmentIndex)
  }

  private func selectTab(_ index: Int) {
    if index != 0 && sweeping {
      stopSweep()
    }
    stressContainer.isHidden = index != 0
    benchContainer.isHidden = index != 1
    if index == 0 {
      performReflow(updateEma: false)
    }
  }

  @objc private func engineChanged() {
    engine = Engine(rawValue: engineControl.selectedSegmentIndex) ?? .exact
    engineControl.selectedSegmentTintColor = engine == .exact ? .systemBlue : .systemOrange
    emaReflowMs = 0
    prepareActiveCorpus()
    performReflow(updateEma: false)
  }

  @objc private func countChanged() {
    let idx = countControl.selectedSegmentIndex
    paraCount = Self.paraCounts[max(0, min(idx, Self.paraCounts.count - 1))]
    emaReflowMs = 0
    scrollView.setContentOffset(.zero, animated: false)
    prepareActiveCorpus()
    performReflow(updateEma: false)
  }

  @objc private func toggleMode() {
    emitAll.toggle()
    modeButton.setTitle(emitAll ? "Mode: All" : "Mode: Doc", for: .normal)
    modeButton.backgroundColor =
      emitAll ? UIColor.systemPurple.withAlphaComponent(0.22) : .secondarySystemFill
    emaReflowMs = 0
    performReflow(updateEma: false)
  }

  @objc private func sliderChanged() {
    currentWidth = CGFloat(widthSlider.value)
    widthLabel.text = "\(Int(currentWidth.rounded())) pt"
    performReflow(updateEma: true)
  }

  @objc private func toggleSweep() {
    if sweeping {
      stopSweep()
    } else {
      startSweep()
    }
  }

  private func startSweep() {
    sweeping = true
    sweepButton.setTitle("⏸ Stop", for: .normal)
    sweepButton.backgroundColor = .systemRed
    lastTick = CACurrentMediaTime()
    let link = CADisplayLink(target: self, selector: #selector(onDisplayLink(_:)))
    link.add(to: .main, forMode: .common)
    displayLink = link
  }

  private func stopSweep() {
    sweeping = false
    sweepButton.setTitle("▶ Sweep", for: .normal)
    sweepButton.backgroundColor = .systemBlue
    displayLink?.invalidate()
    displayLink = nil
  }

  @objc private func onDisplayLink(_ link: CADisplayLink) {
    let now = CACurrentMediaTime()
    let dt = max(0.001, now - lastTick)
    lastTick = now
    let instFps = min(120.0, 1.0 / dt)
    emaFps = emaFps * 0.85 + instFps * 0.15

    sweepPhase += dt * 1.9
    let lo = Double(widthSlider.minimumValue)
    let hi = Double(widthSlider.maximumValue)
    let frac = 0.5 + 0.5 * sin(sweepPhase)
    currentWidth = CGFloat(lo + (hi - lo) * frac)
    widthSlider.value = Float(currentWidth)
    widthLabel.text = "\(Int(currentWidth.rounded())) pt"
    performReflow(updateEma: true)
  }

  func scrollViewDidScroll(_ scrollView: UIScrollView) {
    syncCanvasFrame()
    performReflow(updateEma: false)
  }

  private static func heapInUse() -> Int {
    var stats = malloc_statistics_t()
    malloc_zone_statistics(nil, &stats)
    return Int(stats.size_in_use)
  }

  private func prepareActiveCorpus() {
    if engine == .exact {
      appleCorpus.removeAll(keepingCapacity: false)
      guard let session = host?.session else { return }
      var len = 0
      guard let ptr = exact_session_stress_prepare(session, UInt32(paraCount), &len), len > 0 else {
        return
      }
      let data = Data(bytes: ptr, count: len)
      if let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
        lastPrepareMs = obj["prepareMs"] as? Double ?? 0
        lastKeptBytes = obj["keptBytes"] as? Int ?? 0
      }
      exactPreparedCount = paraCount
    } else {
      // Drop Rust corpus so heap reading reflects Apple CTTypesetter alone.
      if let session = host?.session {
        var len = 0
        _ = exact_session_stress_prepare(session, 1, &len)
        exactPreparedCount = 0
      }
      appleCorpus.removeAll(keepingCapacity: false)
      let font = UIFont.systemFont(ofSize: 15.0)
      let ascent = ceil(font.ascender)
      let lineHeight = ceil(font.ascender) + ceil(-font.descender) + ceil(font.leading)

      let ltrStyle = NSMutableParagraphStyle()
      ltrStyle.baseWritingDirection = .leftToRight
      ltrStyle.alignment = .left
      let rtlStyle = NSMutableParagraphStyle()
      rtlStyle.baseWritingDirection = .rightToLeft
      rtlStyle.alignment = .right

      let ltrOpts: CFDictionary =
        [
          kCTTypesetterOptionAllowUnboundedLayout: true,
          kCTTypesetterOptionForcedEmbeddingLevel: NSNumber(value: 0),
        ] as CFDictionary
      let rtlOpts: CFDictionary =
        [
          kCTTypesetterOptionAllowUnboundedLayout: true,
          kCTTypesetterOptionForcedEmbeddingLevel: NSNumber(value: 1),
        ] as CFDictionary

      let before = Self.heapInUse()
      let t0 = CACurrentMediaTime()
      var list: [ApplePara] = []
      list.reserveCapacity(paraCount)
      for i in 0..<paraCount {
        let (rtl, _, text) = Self.samples[i % Self.samples.count]
        let attrs: [NSAttributedString.Key: Any] = [
          .font: font,
          .foregroundColor: UIColor.label,
          .paragraphStyle: rtl ? rtlStyle : ltrStyle,
        ]
        let ns = NSAttributedString(string: text, attributes: attrs)
        let ts = CTTypesetterCreateWithAttributedStringAndOptions(ns, rtl ? rtlOpts : ltrOpts)!
        list.append(
          ApplePara(
            typesetter: ts,
            utf16Len: (text as NSString).length,
            rtl: rtl,
            lineHeight: lineHeight,
            ascent: ascent
          ))
      }
      lastPrepareMs = (CACurrentMediaTime() - t0) * 1000.0
      lastKeptBytes = max(0, Self.heapInUse() - before)
      appleCorpus = list
    }
  }

  private func performReflow(updateEma: Bool) {
    let scrollY = max(0, scrollView.contentOffset.y)
    let viewportH = max(200, scrollView.bounds.height)
    let reflowMs: Double
    let totalLines: Int

    if engine == .exact {
      guard let session = host?.session else { return }
      var len = 0
      guard
        let ptr = exact_session_stress_reflow(
          session,
          Float(currentWidth),
          Float(scrollY),
          Float(viewportH),
          emitAll ? 1 : 0,
          &len
        ),
        len >= 28
      else { return }
      let buf = UnsafeRawBufferPointer(start: ptr, count: len)
      guard buf[0] == 0x45, buf[1] == 0x58, buf[2] == 0x53, buf[3] == 0x54 else { return }
      let reflowNs = buf.loadUnaligned(fromByteOffset: 4, as: UInt64.self)
      let totalH = CGFloat(buf.loadUnaligned(fromByteOffset: 12, as: Float.self))
      let lines = Int(buf.loadUnaligned(fromByteOffset: 16, as: UInt32.self))
      let visCount = Int(buf.loadUnaligned(fromByteOffset: 24, as: UInt32.self))

      var visible: [VisibleExactPara] = []
      visible.reserveCapacity(visCount)
      var at = 28
      for _ in 0..<visCount {
        guard at + 20 <= len else { break }
        let idx = buf.loadUnaligned(fromByteOffset: at, as: UInt32.self)
        let y = CGFloat(buf.loadUnaligned(fromByteOffset: at + 4, as: Float.self))
        let h = CGFloat(buf.loadUnaligned(fromByteOffset: at + 8, as: Float.self))
        let exglLen = Int(buf.loadUnaligned(fromByteOffset: at + 16, as: UInt32.self))
        at += 20
        guard at + exglLen <= len else { break }
        let decoded = ExglWire.decodeRaw(buf, start: at, length: exglLen)?.lines ?? []
        at += exglLen
        visible.append(VisibleExactPara(index: idx, y: y, height: h, lines: decoded))
      }

      reflowMs = Double(reflowNs) / 1_000_000.0
      totalLines = lines
      lastTotalHeight = totalH
      syncCanvasFrame()
      canvasView.configureExact(
        session: session,
        columnWidth: currentWidth,
        visible: visible
      )
    } else {
      let gap: CGFloat = 10.0
      let wDouble = Double(currentWidth)
      let visTop = max(0, scrollY - 100)
      let visBot = scrollY + viewportH + 100
      let t0 = CACurrentMediaTime()
      var cursorY: CGFloat = 0
      var linesSum = 0
      var visible: [VisibleApplePara] = []
      visible.reserveCapacity(16)

      if emitAll {
        for i in 0..<appleCorpus.count {
          let p = appleCorpus[i]
          var at: CFIndex = 0
          var lines: [CTLine] = []
          var count = 0
          let keepVisible = cursorY <= visBot
          while at < p.utf16Len {
            let step = CTTypesetterSuggestLineBreak(p.typesetter, at, wDouble)
            if step <= 0 { break }
            let ctLine = CTTypesetterCreateLine(p.typesetter, CFRange(location: at, length: step))
            if keepVisible { lines.append(ctLine) }
            at += step
            count += 1
          }
          let h = CGFloat(count) * p.lineHeight
          appleCorpus[i].y = cursorY
          appleCorpus[i].height = h
          appleCorpus[i].lineCount = count
          linesSum += count
          if cursorY + h >= visTop && cursorY <= visBot {
            visible.append(
              VisibleApplePara(
                index: i,
                y: cursorY,
                height: h,
                rtl: p.rtl,
                lineHeight: p.lineHeight,
                ascent: p.ascent,
                ctLines: lines
              ))
          }
          cursorY += h + gap
        }
      } else {
        for i in 0..<appleCorpus.count {
          let p = appleCorpus[i]
          var at: CFIndex = 0
          var count = 0
          while at < p.utf16Len {
            let step = CTTypesetterSuggestLineBreak(p.typesetter, at, wDouble)
            if step <= 0 { break }
            at += step
            count += 1
          }
          let h = CGFloat(count) * p.lineHeight
          appleCorpus[i].y = cursorY
          appleCorpus[i].height = h
          appleCorpus[i].lineCount = count
          linesSum += count
          cursorY += h + gap
        }
        for i in 0..<appleCorpus.count {
          let p = appleCorpus[i]
          if p.y + p.height < visTop { continue }
          if p.y > visBot { break }
          var at: CFIndex = 0
          var lines: [CTLine] = []
          while at < p.utf16Len {
            let step = CTTypesetterSuggestLineBreak(p.typesetter, at, wDouble)
            if step <= 0 { break }
            lines.append(CTTypesetterCreateLine(p.typesetter, CFRange(location: at, length: step)))
            at += step
          }
          visible.append(
            VisibleApplePara(
              index: i,
              y: p.y,
              height: p.height,
              rtl: p.rtl,
              lineHeight: p.lineHeight,
              ascent: p.ascent,
              ctLines: lines
            ))
        }
      }
      reflowMs = (CACurrentMediaTime() - t0) * 1000.0
      totalLines = linesSum
      lastTotalHeight = max(0, cursorY - gap)
      syncCanvasFrame()
      canvasView.configureApple(columnWidth: currentWidth, visible: visible)
    }

    if updateEma && emaReflowMs > 0 {
      emaReflowMs = emaReflowMs * 0.75 + reflowMs * 0.25
    } else {
      emaReflowMs = reflowMs
    }
    updateHud(reflowMs: emaReflowMs, totalLines: totalLines)
  }

  private func updateHud(reflowMs: Double, totalLines: Int) {
    let shownFps =
      sweeping ? Int(emaFps.rounded()) : Int(min(60, 1000.0 / max(16.67, reflowMs)).rounded())
    fpsLabel.text = "\(shownFps) FPS"
    let color: UIColor =
      reflowMs <= 14.0 ? .systemGreen : (reflowMs <= 25.0 ? .systemOrange : .systemRed)
    fpsLabel.textColor =
      sweeping
      ? (shownFps >= 55 ? .systemGreen : (shownFps >= 35 ? .systemOrange : .systemRed)) : color

    let usPerPara = (reflowMs * 1000.0) / Double(max(1, paraCount))
    statsLabel.text = String(
      format: "Reflow: %.2f ms (%.1f µs/p)",
      reflowMs,
      usPerPara
    )
    let heapMb = Double(lastKeptBytes) / (1024.0 * 1024.0)
    subStatsLabel.text = String(
      format: "%d lines · Heap %.1f MB · Prep %.0f ms",
      totalLines,
      heapMb,
      lastPrepareMs
    )
    let frac = CGFloat(min(1.0, reflowMs / 33.33))
    budgetFill.frame = CGRect(
      x: 0,
      y: 0,
      width: max(3, budgetTrack.bounds.width * frac),
      height: budgetTrack.bounds.height
    )
    budgetFill.backgroundColor = color
  }

  @objc private func runBenchmarkTapped() {
    guard !benchRunning else { return }
    benchRunning = true
    benchRunButton.isEnabled = false
    benchRunButton.setTitle("Running on device CPU…", for: .normal)
    benchSpinner.startAnimating()
    let idx = benchCountControl.selectedSegmentIndex
    let count = UInt32(Self.benchCounts[max(0, min(idx, Self.benchCounts.count - 1))])

    DispatchQueue.global(qos: .userInitiated).async { [weak self] in
      var buf = [UInt8](repeating: 0, count: 4096)
      let written = buf.withUnsafeMutableBufferPointer { ptr in
        exact_tier2_benchmark_into(count, ptr.baseAddress, ptr.count)
      }
      let json = String(bytes: buf.prefix(written), encoding: .utf8) ?? "{}"
      DispatchQueue.main.async {
        self?.finishBenchmark(rawJson: json)
      }
    }
  }

  private func finishBenchmark(rawJson: String) {
    benchRunning = false
    benchRunButton.isEnabled = true
    benchRunButton.setTitle("Run Head-to-Head Benchmark", for: .normal)
    benchSpinner.stopAnimating()

    let device = Self.deviceModel()
    let os = UIDevice.current.systemVersion
    if rawJson.hasSuffix("}") {
      let trimmed = String(rawJson.dropLast())
      lastBenchJson = "\(trimmed),\"device\":\"\(device)\",\"ios\":\"\(os)\"}"
    } else {
      lastBenchJson = rawJson
    }
    benchCopyButton.isHidden = false
    benchCopyButton.setTitle("Copy JSON Results", for: .normal)

    for v in benchStack.arrangedSubviews {
      benchStack.removeArrangedSubview(v)
      v.removeFromSuperview()
    }

    if let data = rawJson.data(using: .utf8),
      let r = try? JSONDecoder().decode(BenchResult.self, from: data)
    {
      benchStack.addArrangedSubview(
        makeBenchCard(
          title: "Resize — Prefix Walk (measure only)",
          exactText: String(format: "%.2f µs/p", r.exactWalkUs),
          appleText: String(format: "%.2f µs/p", r.appleWalkUs),
          ratio: r.appleWalkUs / max(0.001, r.exactWalkUs),
          unitNote:
            "PreparedCore::measure_block(None) vs CTTypesetterSuggestLineBreak (\(r.walkLinesExact) vs \(r.walkLinesApple) lines)"
        ))
      benchStack.addArrangedSubview(
        makeBenchCard(
          title: "Resize — Full Glyph Line Emit",
          exactText: String(format: "%.1f µs/p", r.exactResizeUs),
          appleText: String(format: "%.1f µs/p", r.appleResizeUs),
          ratio: r.appleResizeUs / max(0.001, r.exactResizeUs),
          unitNote:
            "\(r.paras) paras × \(r.widths) widths (\(r.linesExact) vs \(r.linesApple) lines)"
        ))
      benchStack.addArrangedSubview(
        makeBenchCard(
          title: "Cold 1st Layout (shape + break)",
          exactText: String(format: "%.1f µs/p", r.exactFirstUs),
          appleText: String(format: "%.1f µs/p", r.appleFirstUs),
          ratio: r.appleFirstUs / max(0.001, r.exactFirstUs),
          unitNote: "12-script corpus, fresh shaper vs fresh CTTypesetter"
        ))
      benchStack.addArrangedSubview(
        makeBenchCard(
          title: "Total (1st layout + 8 resizes)",
          exactText: String(format: "%.1f µs/p", r.exactTotalUs),
          appleText: String(format: "%.1f µs/p", r.appleTotalUs),
          ratio: r.appleTotalUs / max(0.001, r.exactTotalUs),
          unitNote: "End-to-end across initial layout and 8 width sweeps"
        ))
      benchStack.addArrangedSubview(
        makeBenchCard(
          title: "Kept Heap RAM (malloc_zone_statistics)",
          exactText: "\(r.exactKeptBytes) B/p",
          appleText: "\(r.appleKeptBytes) B/p",
          ratio: Double(r.appleKeptBytes) / Double(max(1, r.exactKeptBytes)),
          unitNote: "Retained per-paragraph memory after initial layout"
        ))
      benchOutputLabel.text = lastBenchJson
    } else {
      benchOutputLabel.text = rawJson
    }
    setNeedsLayout()
    layoutIfNeeded()
  }

  private func makeBenchCard(
    title: String,
    exactText: String,
    appleText: String,
    ratio: Double,
    unitNote: String
  ) -> UIView {
    let card = UIView()
    card.backgroundColor = .secondarySystemGroupedBackground
    card.layer.cornerRadius = 12

    let titleLbl = UILabel()
    titleLbl.font = .systemFont(ofSize: 13, weight: .bold)
    titleLbl.text = title

    let badge = UILabel()
    badge.font = .monospacedDigitSystemFont(ofSize: 12, weight: .bold)
    badge.textAlignment = .center
    badge.layer.cornerRadius = 6
    badge.clipsToBounds = true
    if ratio >= 1.02 {
      let pct = Int(((1.0 - 1.0 / ratio) * 100.0).rounded())
      badge.text =
        ratio >= 2.0 ? String(format: " %.1fx faster ", ratio) : " \(pct)% better "
      badge.backgroundColor = UIColor.systemGreen.withAlphaComponent(0.18)
      badge.textColor = .systemGreen
    } else if ratio <= 0.98 {
      let slower = Int(((1.0 / ratio - 1.0) * 100.0).rounded())
      badge.text = " +\(slower)% slower "
      badge.backgroundColor = UIColor.systemOrange.withAlphaComponent(0.18)
      badge.textColor = .systemOrange
    } else {
      badge.text = " ~tie "
      badge.backgroundColor = .tertiarySystemFill
      badge.textColor = .secondaryLabel
    }

    let topRow = UIStackView(arrangedSubviews: [titleLbl, badge])
    topRow.axis = .horizontal
    topRow.spacing = 6
    badge.setContentHuggingPriority(.required, for: .horizontal)
    badge.setContentCompressionResistancePriority(.required, for: .horizontal)

    let vals = UILabel()
    vals.font = .monospacedDigitSystemFont(ofSize: 13, weight: .semibold)
    vals.text = "exact: \(exactText)   ·   Apple: \(appleText)"

    let note = UILabel()
    note.font = .systemFont(ofSize: 11, weight: .regular)
    note.textColor = .secondaryLabel
    note.numberOfLines = 0
    note.text = unitNote

    let stack = UIStackView(arrangedSubviews: [topRow, vals, note])
    stack.axis = .vertical
    stack.spacing = 4
    stack.translatesAutoresizingMaskIntoConstraints = false
    card.addSubview(stack)
    NSLayoutConstraint.activate([
      stack.topAnchor.constraint(equalTo: card.topAnchor, constant: 10),
      stack.bottomAnchor.constraint(equalTo: card.bottomAnchor, constant: -10),
      stack.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 12),
      stack.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -12),
    ])
    return card
  }

  @objc private func copyBenchJson() {
    guard let json = lastBenchJson else { return }
    UIPasteboard.general.string = json
    benchCopyButton.setTitle("Copied JSON to Clipboard ✓", for: .normal)
  }

  private static func deviceModel() -> String {
    var sys = utsname()
    uname(&sys)
    return withUnsafePointer(to: &sys.machine) {
      $0.withMemoryRebound(to: CChar.self, capacity: 1) { String(cString: $0) }
    }
  }

  /// Viewport-sized canvas that paints whichever paragraphs intersect the current scroll window,
  /// avoiding giant CALayer backing stores even when scrolling 3,000+ paragraphs.
  private final class StressCanvasView: UIView {
    var scrollOffsetY: CGFloat = 0
    private var columnWidth: CGFloat = 280
    private var exactSession: UnsafeMutableRawPointer?
    private var exactVisible: [VisibleExactPara] = []
    private var appleVisible: [VisibleApplePara] = []
    private var isApple = false

    func configureExact(
      session: UnsafeMutableRawPointer,
      columnWidth: CGFloat,
      visible: [VisibleExactPara]
    ) {
      self.isApple = false
      self.exactSession = session
      self.columnWidth = columnWidth
      self.exactVisible = visible
      self.appleVisible.removeAll(keepingCapacity: true)
      setNeedsDisplay()
    }

    func configureApple(columnWidth: CGFloat, visible: [VisibleApplePara]) {
      self.isApple = true
      self.columnWidth = columnWidth
      self.appleVisible = visible
      self.exactVisible.removeAll(keepingCapacity: true)
      setNeedsDisplay()
    }

    override func draw(_ rect: CGRect) {
      guard let ctx = UIGraphicsGetCurrentContext() else { return }
      let padX: CGFloat = 12
      let cardPad: CGFloat = 10
      let topMargin: CGFloat = 10
      let cardRect = CGRect(
        x: padX,
        y: 4,
        width: columnWidth + cardPad * 2,
        height: max(0, bounds.height - 8)
      )
      let cardPath = UIBezierPath(roundedRect: cardRect, cornerRadius: 12)
      UIColor.secondarySystemGroupedBackground.resolvedColor(with: traitCollection).setFill()
      cardPath.fill()
      (isApple ? UIColor.systemOrange : UIColor.systemBlue)
        .withAlphaComponent(0.35)
        .setStroke()
      cardPath.lineWidth = 1
      cardPath.stroke()

      let ink = UIColor.label.resolvedColor(with: traitCollection).cgColor
      let textX = padX + cardPad
      let sepColor = UIColor.separator.resolvedColor(with: traitCollection).withAlphaComponent(0.45)

      if !isApple {
        guard let session = exactSession else { return }
        for para in exactVisible {
          let drawY = topMargin + para.y - scrollOffsetY
          if drawY + para.height < -20 || drawY > bounds.height + 20 { continue }
          GlyphTextView.drawLines(
            para.lines,
            in: ctx,
            session: session,
            originX: textX,
            originY: drawY,
            canvasHeight: bounds.height,
            ink: ink
          )
          sepColor.setFill()
          ctx.fill(CGRect(x: textX, y: drawY + para.height + 4.5, width: columnWidth, height: 0.5))
        }
      } else {
        ctx.saveGState()
        ctx.translateBy(x: 0, y: bounds.height)
        ctx.scaleBy(x: 1, y: -1)
        ctx.textMatrix = .identity
        for para in appleVisible {
          let drawY = topMargin + para.y - scrollOffsetY
          if drawY + para.height < -20 || drawY > bounds.height + 20 { continue }
          for (lineIdx, ctLine) in para.ctLines.enumerated() {
            let lineW = CGFloat(CTLineGetTypographicBounds(ctLine, nil, nil, nil))
            let x = para.rtl ? (textX + max(0, columnWidth - lineW)) : textX
            let baselineY = drawY + CGFloat(lineIdx) * para.lineHeight + para.ascent
            ctx.textPosition = CGPoint(x: x, y: bounds.height - baselineY)
            CTLineDraw(ctLine, ctx)
          }
          ctx.setFillColor(sepColor.cgColor)
          ctx.fill(
            CGRect(
              x: textX,
              y: bounds.height - (drawY + para.height + 5.0),
              width: columnWidth,
              height: 0.5
            ))
        }
        ctx.restoreGState()
      }
    }
  }
}

extension SessionView {
  func bringTier2StressLabToFront() {
    if let lab = subviews.first(where: { $0 is Tier2StressLabView }) {
      bringSubviewToFront(lab)
    }
  }

  func runTier2BenchIfRequested(_ raw: UnsafeMutableRawPointer) {
    if CommandLine.arguments.contains("--tier2-bench") {
      let json = stringBytes { exact_session_tier2_benchmark(raw, $0) }
      let line = "exact-tier2-bench \(json)\n"
      fputs(line, stdout)
      fflush(stdout)
      NSLog("%@", "exact-tier2-bench \(json)")
      return
    }
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      if self.subviews.contains(where: { $0 is Tier2StressLabView }) { return }
      let lab = Tier2StressLabView(host: self)
      lab.frame = self.bounds
      lab.autoresizingMask = [.flexibleWidth, .flexibleHeight]
      lab.layer.zPosition = 1000
      self.addSubview(lab)
      self.bringSubviewToFront(lab)
    }
  }
}
