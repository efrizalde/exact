import CoreText
import UIKit
import os

func makeSizingLabel() -> UILabel { UILabel() }

func measureStyledText(
  _ runs: UnsafePointer<ExactSceneMeasureRun>?, _ count: Int,
  _ paragraph: UnsafePointer<ExactSceneMeasureParagraph>?, _ bytes: UnsafePointer<UInt8>?,
  _ byteCount: Int, _ width: Float, _ output: UnsafeMutablePointer<ExactSceneMetrics>?
) {
  guard let runs, let paragraph, let bytes, let output else { return }
  let styles = UnsafeBufferPointer(start: runs, count: count)
  let arena = UnsafeBufferPointer(start: bytes, count: byteCount)
  guard Thread.isMainThread else {
    #if DEVELOPMENT
      preconditionFailure("styled text measurement must arrive on the main thread")
    #else
      output.pointee = StyledTextMeasurer(observingEnvironment: false)
        .measureUncached(styles, paragraph.pointee, arena, width)
      return
    #endif
  }
  output.pointee = StyledTextMeasurer.shared.measure(styles, paragraph.pointee, arena, width)
}

struct MeasurementFont: Hashable {
  let size, weight, slant, stretch, optical, family, numeric, ligatures: UInt32
  let variations, features: String

  init(_ style: ExactSceneResolvedStyle, _ bytes: UnsafeBufferPointer<UInt8>) {
    (size, weight, slant, stretch) = (
      style.size.bitPattern, style.weight, style.slant, style.stretch.bitPattern
    )
    (optical, family, numeric, ligatures) = (
      style.optical, style.family, style.numeric, style.ligatures
    )
    variations = measurementSlice(style.variations_offset, style.variations_count, bytes)
    features = measurementSlice(style.features_offset, style.features_count, bytes)
  }

  var usesPlainSystemFont: Bool {
    let s = Float(bitPattern: stretch)
    return family <= 2 && (s == 0 || s == 100) && optical == 0 && ligatures == 0
      && variations.isEmpty && features.isEmpty
  }

  func resolve() -> UIFont {
    let points = CGFloat(Float(bitPattern: size))
    var weight = textWeight(self.weight)
    #if DEVELOPMENT
      if ProcessInfo.processInfo.arguments.contains("weighted-label-measured-regular") {
        weight = .regular
      }
    #endif
    if family >= 8,
      let custom = resolveCustomMeasureFontHook(
        StyledTextMeasurer.shared, family, points, self.weight, slant)
    {
      return applyMeasurementTypography(typographyFont(custom, 0, numeric), self, points)
    }
    let base: UIFont
    switch family {
    case 5, 6: base = UIFont.monospacedSystemFont(ofSize: points, weight: weight)
    case 3, 4, 7:
      let sys = UIFont.systemFont(ofSize: points, weight: weight)
      base =
        sys.fontDescriptor.withDesign(family == 7 ? .rounded : .serif)
        .map { UIFont(descriptor: $0, size: points) } ?? sys
    default: base = UIFont.systemFont(ofSize: points, weight: weight)
    }
    return applyMeasurementTypography(typographyFont(base, slant, numeric), self, points)
  }
}

private func measurementSlice(
  _ offset: UInt32, _ count: UInt32, _ bytes: UnsafeBufferPointer<UInt8>
) -> String {
  let (start, len) = (Int(offset), Int(count))
  guard len > 0, start >= 0, start + len <= bytes.count else { return "" }
  let raw = String(
    decoding: UnsafeBufferPointer(rebasing: bytes[start..<(start + len)]), as: UTF8.self)
  return raw == "normal" ? "" : raw
}

private func applyMeasurementTypography(
  _ base: UIFont, _ key: MeasurementFont, _ points: CGFloat
) -> UIFont {
  guard !key.usesPlainSystemFont else { return base }
  var font = base
  let (stretch, ownOptical) = (CGFloat(Float(bitPattern: key.stretch)), key.optical != 0)
  let hasStretch = stretch > 0 && stretch != 100
  let parsedVars = parseFontTagEntries(key.variations).compactMap { tag, rest -> (UInt32, Float)? in
    guard let value = Float(rest), value.isFinite else { return nil }
    return (tag.utf8.reduce(0) { ($0 << 8) | UInt32($1) }, value)
  }
  if hasStretch || ownOptical || !parsedVars.isEmpty {
    let supported = Set(
      (CTFontCopyVariationAxes(font as CTFont) as? [[CFString: Any]] ?? []).compactMap {
        ($0[kCTFontVariationAxisIdentifierKey] as? NSNumber)?.uint32Value
      })
    var axes = CTFontCopyVariation(font as CTFont) as? [NSNumber: NSNumber] ?? [:]
    let opsz: UInt32 = 0x6f70_737a
    if ownOptical { axes[opsz as NSNumber] = nil }
    if hasStretch, supported.contains(0x7764_7468) {
      axes[0x7764_7468 as NSNumber] = stretch as NSNumber
    }
    for (tag, val) in parsedVars where supported.contains(tag) {
      axes[tag as NSNumber] = val as NSNumber
    }
    if !ownOptical, supported.contains(opsz), axes[opsz as NSNumber] == nil {
      axes[opsz as NSNumber] = points as NSNumber
    }
    if !axes.isEmpty || ownOptical {
      var attrs: [CFString: Any] = [kCTFontVariationAttribute: axes]
      if ownOptical { attrs[kCTFontOpticalSizeAttribute] = "none" }
      let desc = CTFontDescriptorCreateWithAttributes(attrs as CFDictionary)
      font = CTFontCreateCopyWithAttributes(font as CTFont, points, nil, desc) as UIFont
    }
  }
  var otFeatures: [(String, Int)] = []
  let ligBits = Int(key.ligatures)
  if ligBits != 0 {
    for (tags, shift) in [(["liga", "clig"], 0), (["dlig"], 2), (["hlig"], 4), (["calt"], 6)] {
      let (on, off) = ((ligBits >> shift) & 1 != 0, (ligBits >> (shift + 1)) & 1 != 0)
      if on || off { otFeatures += tags.map { ($0, on ? 1 : 0) } }
    }
  }
  for (tag, rest) in parseFontTagEntries(key.features) {
    let val = rest.isEmpty || rest == "on" ? 1 : (rest == "off" ? 0 : Int(rest))
    guard let val, val >= 0 else { continue }
    otFeatures.removeAll { $0.0 == tag }
    otFeatures.append((tag, val))
  }
  if !otFeatures.isEmpty {
    if key.numeric == 1 && !otFeatures.contains(where: { $0.0 == "tnum" }) {
      otFeatures.insert(("tnum", 1), at: 0)
    }
    let settings =
      otFeatures.map {
        [kCTFontOpenTypeFeatureTag: $0.0, kCTFontOpenTypeFeatureValue: $0.1]
      } as CFArray
    let desc = CTFontDescriptorCreateWithAttributes(
      [kCTFontFeatureSettingsAttribute: settings] as CFDictionary)
    font = CTFontCreateCopyWithAttributes(font as CTFont, points, nil, desc) as UIFont
  }
  return font
}

private func parseFontTagEntries(_ css: String) -> [(String, String)] {
  css.split(separator: ",").compactMap { raw in
    let part = raw.trimmingCharacters(in: .whitespaces)
    guard let q = part.first, q == "\"" || q == "'",
      let end = part.dropFirst().firstIndex(of: q)
    else { return nil }
    let tag = String(part[part.index(after: part.startIndex)..<end])
    guard tag.utf8.count == 4 else { return nil }
    return (tag, part[part.index(after: end)...].trimmingCharacters(in: .whitespaces))
  }
}

func measurementText(_ run: ExactSceneMeasureRun, _ bytes: UnsafeBufferPointer<UInt8>) -> String {
  String(
    decoding: UnsafeBufferPointer(
      rebasing: bytes[Int(run.text_offset)..<Int(run.text_offset + run.text_count)]),
    as: UTF8.self)
}

// Intrinsic advances round up to one core layout unit. A whole-point
// ceiling here can shift a trailing label by three device pixels.
func layoutAdvance(_ value: CGFloat) -> Float {
  let width = ceil(value * 64) / 64
  let answer = Float(width)
  return CGFloat(answer) < width ? answer.nextUp : answer
}

// Resolve min-content after joining runs, so a font change within a word
// cannot introduce a break. Foundation and Core Text use UTF-16 offsets.
func fittingWidth(
  _ offer: Float, _ content: NSAttributedString, _ wrap: UInt32,
  _ resources: TextMeasurementResources
) -> Float {
  guard offer == 0 && offer.sign == .minus else { return offer }
  let text = content.string as NSString
  guard text.length > 0 else { return 0 }
  let setter = CTTypesetterCreateWithAttributedString(content)
  var widest: Double = 0
  func measure(_ range: CFRange) {
    let line = CTTypesetterCreateLine(setter, range)
    let width = CTLineGetTypographicBounds(line, nil, nil, nil)
    widest = max(widest, width - CTLineGetTrailingWhitespaceWidth(line))
  }
  if wrap == 2 {  // overflow-wrap: anywhere
    var offset = 0
    while offset < text.length {
      let range = text.rangeOfComposedCharacterSequence(at: offset)
      measure(CFRange(location: range.location, length: range.length))
      offset = NSMaxRange(range)
    }
  } else if (0..<text.length).allSatisfy({ offset in
    let unit = text.character(at: offset)
    return unit == 32 || (48...57).contains(unit) || (97...122).contains(unit | 32)
      || (unit == 46 && offset + 1 == text.length && offset > 0
        && text.character(at: offset - 1) != 32)
  }) {
    // ASCII words with an optional final period break after complete runs of spaces.
    var start = 0
    for end in 1..<text.length
    where text.character(at: end - 1) == 32 && text.character(at: end) != 32 {
      measure(CFRange(location: start, length: end - start))
      start = end
    }
    measure(CFRange(location: start, length: text.length - start))
  } else {
    let range = CFRange(location: 0, length: text.length)
    let tokens: CFStringTokenizer
    if let held = resources.breaks {
      CFStringTokenizerSetString(held, text, range)
      tokens = held
    } else {
      guard
        let made = CFStringTokenizerCreate(nil, text, range, kCFStringTokenizerUnitLineBreak, nil)
      else { return .infinity }
      resources.breaks = made
      tokens = made
    }
    // Keep the native line breaker without retaining the measured paragraph.
    defer { CFStringTokenizerSetString(tokens, "" as CFString, CFRange()) }
    while !CFStringTokenizerAdvanceToNextToken(tokens).isEmpty {
      measure(CFStringTokenizerGetCurrentTokenRange(tokens))
    }
  }
  return layoutAdvance(widest)
}

final class StyledTextMeasurer {
  // Only the main-thread callback and the main-queue memory warning touch these tables.
  static let shared = StyledTextMeasurer(observingEnvironment: true)
  private var cache: MeasurementCache?
  // The metric table holds at most 1 MiB. The font, typography attribute, and ASCII
  // glyph table caches hold at most 64 entries each. Plain labels use ten paragraph style slots.
  var byteCount: Int { cache?.byteCount ?? 0 }
  private var traits: UITraitCollection?
  private var generation: UInt64 = 0
  private let environmentChanges = OSAllocatedUnfairLock(initialState: UInt64(0))
  private var observers: [NSObjectProtocol] = []
  private var fonts: [(MeasurementFont, UIFont)] = []
  private var resources = TextMeasurementResources()

  fileprivate init(observingEnvironment: Bool) {
    guard observingEnvironment else { return }
    let changes = environmentChanges
    observers = [
      Notification.Name(kCTFontManagerRegisteredFontsChangedNotification as String),
      NSLocale.currentLocaleDidChangeNotification,
      UIContentSizeCategory.didChangeNotification,
      UIAccessibility.boldTextStatusDidChangeNotification,
    ].map { name in
      NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { _ in
        changes.withLock { $0 &+= 1 }
      }
    }
    observers.append(
      NotificationCenter.default.addObserver(
        forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main
      ) { [weak self] _ in
        changes.withLock { $0 &+= 1 }
        self?.clearMeasurements()
      })
  }

  deinit {
    for observer in observers { NotificationCenter.default.removeObserver(observer) }
  }

  private func checkEnvironment() {
    let current = UITraitCollection.current
    let change = environmentChanges.withLock { $0 }
    guard traits !== current || generation != change else { return }
    if generation != change || measurementTraitsChanged(current) { clearMeasurements() }
    traits = current
    generation = change
  }

  private func measurementTraitsChanged(_ current: UITraitCollection) -> Bool {
    guard let traits else { return false }
    if traits.preferredContentSizeCategory != current.preferredContentSizeCategory
      || traits.legibilityWeight != current.legibilityWeight
      || traits.displayScale != current.displayScale
      || traits.layoutDirection != current.layoutDirection
    {
      return true
    }
    if #available(iOS 17.0, *), traits.typesettingLanguage != current.typesettingLanguage {
      return true
    }
    if #available(iOS 26.0, *) {
      return traits.resolvesNaturalAlignmentWithBaseWritingDirection
        != current.resolvesNaturalAlignmentWithBaseWritingDirection
    }
    return false
  }

  private func clearMeasurements() {
    cache = nil
    fonts.removeAll()
    resources = TextMeasurementResources()
  }

  private func font(_ style: ExactSceneResolvedStyle, _ bytes: UnsafeBufferPointer<UInt8>) -> UIFont
  {
    let key = MeasurementFont(style, bytes)
    if let (_, font) = fonts.first(where: { $0.0 == key }) { return font }
    let font = key.resolve()
    if fonts.count == 64 { fonts.removeAll(keepingCapacity: true) }
    fonts.append((key, font))
    return font
  }

  private func contentKey(
    _ runs: UnsafeBufferPointer<ExactSceneMeasureRun>, _ paragraph: ExactSceneMeasureParagraph,
    _ bytes: UnsafeBufferPointer<UInt8>, in key: UnsafeMutableRawBufferPointer
  ) -> UnsafeRawBufferPointer? {
    // Copy only named slices, in run order. The arena can be a whole paragraph
    // while a run describes one word. Normalized offsets make equal words share a key.
    let runSize = MemoryLayout<ExactSceneMeasureRun>.stride
    let runsOffset = MemoryLayout<Int>.stride + MemoryLayout<ExactSceneMeasureParagraph>.stride
    guard runs.count <= (key.count - runsOffset) / runSize else { return nil }
    let payload = runsOffset + runs.count * runSize
    var end = payload
    func append(_ offset: inout UInt32, _ count: UInt32) -> Bool {
      let length = Int(count)
      guard length <= key.count - end else { return false }
      if length == 0 {
        offset = 0
        return true
      }
      precondition(Int(offset) + length <= bytes.count, "measurement range exceeds its arena")
      key.baseAddress!.advanced(by: end).copyMemory(
        from: bytes.baseAddress!.advanced(by: Int(offset)), byteCount: length)
      offset = UInt32(end - payload)
      end += length
      return true
    }
    func appendStyle(_ style: inout ExactSceneResolvedStyle) -> Bool {
      let variations = style.variations_count
      let features = style.features_count
      return append(&style.variations_offset, variations)
        && append(&style.features_offset, features)
    }
    var p = paragraph
    guard appendStyle(&p.strut) else { return nil }
    key.storeBytes(of: runs.count, as: Int.self)
    key.storeBytes(
      of: p, toByteOffset: MemoryLayout<Int>.stride, as: ExactSceneMeasureParagraph.self)
    for (index, source) in runs.enumerated() {
      var run = source
      let count = run.text_count
      guard append(&run.text_offset, count), appendStyle(&run.style) else { return nil }
      key.storeBytes(
        of: run, toByteOffset: runsOffset + index * runSize, as: ExactSceneMeasureRun.self)
    }
    return UnsafeRawBufferPointer(start: key.baseAddress, count: end)
  }

  func measure(
    _ runs: UnsafeBufferPointer<ExactSceneMeasureRun>, _ paragraph: ExactSceneMeasureParagraph,
    _ bytes: UnsafeBufferPointer<UInt8>, _ offer: Float
  ) -> ExactSceneMetrics {
    checkEnvironment()
    // UIKit treats a definite zero as unbounded. Keep the min-content
    // proposal separate from its natural answer in the cache.
    let width: Float = offer == 0 && offer.sign == .plus ? .infinity : offer
    return withUnsafeTemporaryAllocation(byteCount: 4 * 1024, alignment: 16) { scratch in
      guard let key = contentKey(runs, paragraph, bytes, in: scratch) else {
        return measureUncached(runs, paragraph, bytes, width)
      }
      var hasher = Hasher()
      hasher.combine(bytes: key)
      let digest = hasher.finalize()
      if let hit = cache?.lookup(key, digest, width) { return hit }
      if width.isFinite && width > 0,
        let natural = cache?.lookup(key, digest, .infinity),
        natural.width <= width, canReuseNatural(runs, paragraph, bytes)
      {
        return natural
      }
      let result = measureUncached(runs, paragraph, bytes, width)
      if cache == nil { cache = MeasurementCache() }
      cache!.keep(result, key, digest, width)
      return result
    }
  }

  private func canReuseNatural(
    _ runs: UnsafeBufferPointer<ExactSceneMeasureRun>, _ paragraph: ExactSceneMeasureParagraph,
    _ bytes: UnsafeBufferPointer<UInt8>
  ) -> Bool {
    // Finite bounds can change the width UIKit reports for aligned multiline content.
    guard runs.count == 1, paragraph.direction != SceneKernelDirection.rtl.rawValue else {
      return false
    }
    let alignment = textAlignment(paragraph.alignment)
    guard alignment == .left || alignment == .natural || alignment == .center else { return false }
    let run = runs[0]
    let text = bytes[Int(run.text_offset)..<Int(run.text_offset + run.text_count)]
    return text.first.map { $0 > 32 } == true && text.last.map { $0 > 32 } == true
      && text.allSatisfy { (32...126).contains($0) }
  }

  fileprivate func measureUncached(
    _ runs: UnsafeBufferPointer<ExactSceneMeasureRun>, _ paragraph: ExactSceneMeasureParagraph,
    _ bytes: UnsafeBufferPointer<UInt8>, _ width: Float
  ) -> ExactSceneMetrics {
    let metrics = resources.measure(runs, paragraph, bytes, width) { self.font($0, bytes) }
    #if FIELD && NATIVE_HINTS
      // Only the native scene header declares single_line_field. The sample's width is stable;
      // UIKit supplies the space around the line in the editor, and the box adds padding.
      if paragraph.single_line_field != 0, Thread.isMainThread, let run = runs.first {
        let editor = UITextField()
        editor.font = font(run.style, bytes)
        editor.text = measurementText(run, bytes)
        let height = max(metrics.height, Float(editor.intrinsicContentSize.height))
        return ExactSceneMetrics(
          width: metrics.width, height: height,
          baseline: metrics.baseline + (height - metrics.height) / 2)
      }
    #endif
    return trimMetrics(paragraph, metrics, font(paragraph.strut, bytes))
  }
}

@inline(__always) private func trimMetrics<P>(
  _: P, _ metrics: ExactSceneMetrics, _: @autoclosure () -> UIFont
) -> ExactSceneMetrics { metrics }

// The ring lives in insertion order. Bucket links refer to its slots, so a key
// has just one allocation and evicting the oldest entry never probes a bucket.
private struct MeasurementCache: ~Copyable {
  private struct Entry {
    var key: UnsafeMutableRawPointer? = nil
    var digest = 0
    var length: Int32 = 0
    var allocated: Int32 = 0
    var width: UInt32 = 0
    var next: Int32 = -1
    var previous: Int32 = -1
    var metrics = ExactSceneMetrics()
  }

  private static let capacity = 4_096
  private static let bucketCount = 8_192
  private static let byteLimit = 1_024 * 1_024
  private let entries = UnsafeMutablePointer<Entry>.allocate(capacity: capacity)
  private let buckets = UnsafeMutablePointer<Int32>.allocate(capacity: bucketCount)
  private var first = 0
  private var count = 0
  private(set) var byteCount = 0

  init() {
    entries.initialize(repeating: Entry(), count: Self.capacity)
    buckets.initialize(repeating: -1, count: Self.bucketCount)
    byteCount =
      malloc_size(entries) + malloc_size(buckets)
      + MemoryLayout<MeasurementCache?>.stride
  }

  deinit {
    for offset in 0..<count {
      entries[(first + offset) % Self.capacity].key!.deallocate()
    }
    entries.deinitialize(count: Self.capacity)
    entries.deallocate()
    buckets.deallocate()
  }

  private func bucket(_ digest: Int, _ width: UInt32) -> Int {
    let mixed = (UInt64(width) &* 0x9e37_79b9_7f4a_7c15) >> 32
    return (digest ^ Int(mixed)) & (Self.bucketCount - 1)
  }

  func lookup(_ key: UnsafeRawBufferPointer, _ digest: Int, _ width: Float)
    -> ExactSceneMetrics?
  {
    let bits = width.bitPattern
    var index = buckets[bucket(digest, bits)]
    while index >= 0 {
      let entry = entries[Int(index)]
      if entry.digest == digest, entry.width == bits, entry.length == key.count,
        memcmp(entry.key!, key.baseAddress!, key.count) == 0
      {
        return entry.metrics
      }
      index = entry.next
    }
    return nil
  }

  mutating func keep(
    _ metrics: ExactSceneMetrics, _ key: UnsafeRawBufferPointer, _ digest: Int, _ width: Float
  ) {
    let stored = UnsafeMutableRawPointer.allocate(byteCount: key.count, alignment: 16)
    let allocated = malloc_size(stored)
    while count == Self.capacity || byteCount + allocated > Self.byteLimit {
      evict()
    }
    stored.copyMemory(from: key.baseAddress!, byteCount: key.count)
    let index = (first + count) % Self.capacity
    let bucket = bucket(digest, width.bitPattern)
    let next = buckets[bucket]
    if next >= 0 { entries[Int(next)].previous = Int32(index) }
    buckets[bucket] = Int32(index)
    entries[index] = Entry(
      key: stored, digest: digest, length: Int32(key.count), allocated: Int32(allocated),
      width: width.bitPattern, next: next, metrics: metrics)
    count += 1
    byteCount += allocated
  }

  private mutating func evict() {
    let entry = entries[first]
    if entry.previous < 0 {
      buckets[bucket(entry.digest, entry.width)] = entry.next
    } else {
      entries[Int(entry.previous)].next = entry.next
    }
    if entry.next >= 0 { entries[Int(entry.next)].previous = entry.previous }
    entry.key!.deallocate()
    byteCount -= Int(entry.allocated)
    first = (first + 1) % Self.capacity
    count -= 1
  }
}
@inline(__always) private func resolveCustomMeasureFontHook<T: AnyObject>(
  _: T, _: UInt32, _: CGFloat, _: UInt32, _: UInt32
) -> UIFont? { nil }
