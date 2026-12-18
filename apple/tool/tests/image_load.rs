#![cfg(target_os = "macos")]

//! Simulator checks for UIKit image load and error handlers.
//!
//! Compiles the real production Swift sources (`ImageHost.swift`, `ImageView.swift`,
//! `ImageLoader.swift`, `ImageLoad.swift`, `ImageDecodeScheduler.swift`, `ImageDiskCache.swift`, `ImagePixels.swift`)
//! for `iphonesimulator` and executes them on an iOS Simulator via `xcrun simctl spawn` to verify:
//! 1. Successful image loads dispatch `SceneNativeEvent.load` asynchronously after `imageFace`
//!    and `reportImageSizes` (no re-entrancy inside `apply()`).
//! 2. Repeated `imageFace` with the same `(generation, kind, source)` does not double-fire `load`.
//! 3. Changing `source` to a new image fires `load` once for the new source (including after a
//!    failed intermediate source).
//! 4. Missing images dispatch `error` once. Clearing a source delivers neither event.
//! 5. Stale source, generation, and replaced/recycled view fences drop stale `load` completions.
//! 6. Row-raster `reportNaturalImageSize` (without a mounted `SceneImageView`) fires `load` once.
//! 7. Dropping a hook or a stale-source check, or sending a load on failure, fails the test.
//! 8. P9: compiling `ImageHost.swift` without `ImageLoad.swift` / `SceneNativeEvent` under
//!    `-Osize -whole-module-optimization` emits zero `ImageLoadHost` or hook symbols.

use exact_apple_tool::simulator::Simulator;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn sim_sdk() -> String {
    let out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("xcrun iphonesimulator sdk path");
    assert!(out.status.success(), "missing iphonesimulator SDK");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn sim_target() -> String {
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    format!("{arch}-apple-ios16.0-simulator")
}

const COMMON_STUBS_SWIFT: &str = r#"
import Foundation
import UIKit

enum SceneTable: UInt32 { case imagesource = 1, imagestyle = 2, textstyle = 3 }
struct ExactSceneTextStyle { var weight: UInt32 }
enum SceneFlag { static let imageLazy: UInt32 = 1 << 0 }

struct ExactSceneHeader {
  var session: UInt64 = 1
  var revision: UInt64 = 1
  var generation: UInt64 = 1
}

struct ExactSceneNode {
  var node: UInt32
  var generation: UInt32
  var flags: UInt32 = 0
  var frame: CGRect = CGRect(x: 0, y: 0, width: 40, height: 40)
}

struct ExactSceneImageSource {
  var kind: UInt32
}

struct ExactSceneImageStyle {
  var fit: UInt32 = 0
  var extend: UInt32 = 0
  var tint: UInt32 = 0
  var light: UInt32 = 0
  var dark: UInt32 = 0
  var symbol_rendering: UInt32 = 0
  var symbol_ink: UInt32 = 0
  var palette_count: UInt32 = 0
  var palette_1_light: UInt32 = 0
  var palette_1_dark: UInt32 = 0
  var palette_1_role: UInt32 = 0
  var palette_2_light: UInt32 = 0
  var palette_2_dark: UInt32 = 0
  var palette_2_role: UInt32 = 0
  var palette_3_light: UInt32 = 0
  var palette_3_dark: UInt32 = 0
  var palette_3_role: UInt32 = 0
}

struct ExactSceneNaturalImageSize {
  var session: UInt64
  var revision: UInt64
  var node: UInt32
  var generation: UInt32
  var width: Float
  var height: Float
  var source_offset: UInt32
  var source_count: UInt32
}

func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var count = 0
  guard let ptr = read(&count), count > 0 else { return "" }
  return String(decoding: UnsafeBufferPointer(start: ptr, count: count), as: UTF8.self)
}

private final class StubStore {
  var sources: [UInt32: [UInt8]] = [:]
  var sizeBatches: [[(UInt32, Float, Float, String)]] = []
}

func exact_images_snapshot_source(
  _ raw: UnsafeRawPointer?, _ id: UInt32, _ count: UnsafeMutablePointer<Int>?
) -> UnsafePointer<UInt8>? {
  guard let raw else {
    count?.pointee = 0
    return nil
  }
  let snap = Unmanaged<Snapshot>.fromOpaque(raw).takeUnretainedValue()
  guard let bytes = snap.sourceBytes[id], !bytes.isEmpty else {
    count?.pointee = 0
    return nil
  }
  count?.pointee = bytes.count
  return bytes.withUnsafeBufferPointer { $0.baseAddress }
}

func exact_images_sizes(
  _ session: UnsafeMutableRawPointer?,
  _ rows: UnsafePointer<ExactSceneNaturalImageSize>?,
  _ count: Int,
  _ arena: UnsafePointer<UInt8>?,
  _ arenaCount: Int
) -> Bool {
  guard let session, let rows, count > 0 else { return true }
  let host = Unmanaged<SessionView>.fromOpaque(session).takeUnretainedValue()
  var batch: [(UInt32, Float, Float, String)] = []
  for i in 0..<count {
    let r = rows[i]
    let src: String
    if let arena, r.source_count > 0, Int(r.source_offset + r.source_count) <= arenaCount {
      src = String(
        decoding: UnsafeBufferPointer(
          start: arena.advanced(by: Int(r.source_offset)), count: Int(r.source_count)),
        as: UTF8.self)
    } else {
      src = ""
    }
    batch.append((r.node, r.width, r.height, src))
  }
  host.sizeReports.append(batch)
  return true
}

func listSymbolConfiguration(_ snapshot: Snapshot, _ id: UInt32) -> UIImage.SymbolConfiguration? { nil }

final class Snapshot {
  var raw: UnsafeMutableRawPointer { Unmanaged.passUnretained(self).toOpaque() }
  var header = ExactSceneHeader()
  var nodes: [UInt32: ExactSceneNode] = [:]
  var styles: [UInt32: ExactSceneImageStyle] = [:]
  var imageSources: [UInt32: ExactSceneImageSource] = [:]
  var sourceBytes: [UInt32: [UInt8]] = [:]
  var names: [UInt32: String] = [:]
  var fonts: [UInt32: UIFont] = [:]
  var onlyWeight = false
  func font(_ id: UInt32) -> Float? { onlyWeight ? nil : fonts[id].map { Float($0.pointSize) } }

  func setSource(_ id: UInt32, kind: UInt32, source: String) {
    imageSources[id] = ExactSceneImageSource(kind: kind)
    sourceBytes[id] = Array(source.utf8)
  }

  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func name(_ id: UInt32) -> String { names[id] ?? "" }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .imagesource: return imageSources[id] as? T
    case .imagestyle: return styles[id] as? T
    case .textstyle: return onlyWeight ? ExactSceneTextStyle(weight: 900) as? T : nil
    }
  }
}

final class SessionView: UIView {
  func platformFont(_ id: UInt32) -> UIFont { snapshot!.fonts[id]! }
  func symbolImage(_ key: String) -> UIImage? {
    UIImage(systemName: key, compatibleWith: traitCollection)
  }
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(self).toOpaque() }
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var acknowledgement: CFRunLoopObserver? = nil
  var contentRect = CGRect(x: 0, y: 0, width: 390, height: 844)
  let imageLoader = ImageLoader()
  var pendingImageSizes: [UInt32: (ExactSceneNaturalImageSize, String)] = [:]
  var imageSizePosted = false
  var sizeReports: [[(UInt32, Float, Float, String)]] = []
  var refusals: [String] = []

  func configureImageMountProbe(_ view: SceneImageView) {}
  func sessionError() -> String { "" }
  func refuse(_ msg: String) { refusals.append(msg) }
  func take() {}
}

extension SceneImageView {
  @inline(__always) func notifyImageMountRemoved(cancelled: Bool) {}
  @inline(__always) func notifyImageMountRequested(from: CGSize, to: CGSize, replacing: Bool) {}
  @inline(__always) func clearImageScopeTint() {}
}
"#;

const IMAGE_LOAD_HARNESS_SWIFT: &str = r#"
import Foundation
import UIKit

enum SceneNativeEvent: UInt32 {
  case activate = 0, load = 21, imageerror = 38
}

struct ExactSceneTarget {
  var revision: UInt64
  var node: UInt32
  var generation: UInt32
}

struct NativeTarget {
  var target: ExactSceneTarget
}

extension Snapshot {
  func nativeTarget(_ id: UInt32) -> NativeTarget? {
    guard let n = node(id) else { return nil }
    return NativeTarget(
      target: ExactSceneTarget(revision: header.revision, node: id, generation: n.generation))
  }
}

private final class EventLog {
  var events: [(UInt32, UInt32, UInt64, SceneNativeEvent, Int)] = []
  var onRunPosted: ((UInt32, UInt64) -> Void)?
}

private final class LogKey { static let token = LogKey() }

extension SessionView {
  private var logBox: EventLog {
    let key = Unmanaged.passUnretained(LogKey.token).toOpaque()
    if let existing = objc_getAssociatedObject(self, key) as? EventLog { return existing }
    let created = EventLog()
    objc_setAssociatedObject(self, key, created, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return created
  }

  var eventLog: [(UInt32, UInt32, UInt64, SceneNativeEvent, Int)] { logBox.events }
  var onRunPosted: ((UInt32, UInt64) -> Void)? {
    get { logBox.onRunPosted }
    set { logBox.onRunPosted = newValue }
  }

  @discardableResult func nativeInput(
    _ input: NativeTarget, _ kind: SceneNativeEvent, request: UInt64 = 0, value: String = "",
    reportError: Bool = true
  ) -> Bool {
    logBox.events.append(
      (input.target.node, input.target.generation, input.target.revision, kind, sizeReports.count))
    let node = input.target.node
    let rev = input.target.revision
    DispatchQueue.main.async { [weak self] in
      self?.logBox.onRunPosted?(node, rev)
    }
    return true
  }
}

// Mirror exact generated Links.swift hooks for `image_load = true`.
@MainActor @inline(__always) func syncImageLoadSourceHook(
  _ view: SessionView, _ id: UInt32, _ generation: UInt32, _ kind: UInt32, _ source: String
) {
  ImageLoadHost.syncSource(view, id: id, generation: generation, kind: kind, source: source)
}
@MainActor @inline(__always) func notifyImageLoadedHook(
  _ view: SessionView, _ id: UInt32, _ generation: UInt32, _ kind: UInt32, _ source: String,
  _ imageView: UIView?
) {
  ImageLoadHost.notify(
    view, id: id, generation: generation, kind: kind, source: source, view: imageView, event: .load)
}
@MainActor @inline(__always) func notifyImageFailedHook(
  _ view: SessionView, _ id: UInt32, _ generation: UInt32, _ kind: UInt32, _ source: String,
  _ imageView: UIView?
) {
  ImageLoadHost.notify(
    view, id: id, generation: generation, kind: kind, source: source, view: imageView, event: .imageerror)
}
@MainActor @inline(__always) func resetImageLoadHook(_ view: SessionView, _ id: UInt32) {
  ImageLoadHost.reset(view, id: id)
}
@MainActor @inline(__always) func resumeImageLoadHost(_ view: SessionView) {
  ImageLoadHost.resume(view)
}
@MainActor @inline(__always) func closeImageLoadHost(_ view: SessionView) {
  ImageLoadHost.detach(from: view)
}

@main
@MainActor
struct ImageLoadMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func pump() {
    RunLoop.main.run(until: Date().addingTimeInterval(0.05))
  }

  static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let snap = host.snapshot!

    // 1. Synchronous symbol load: must NOT fire synchronously inside imageFace (no re-entrancy),
    //    must fire once asynchronously AFTER reportImageSizes, and must NOT re-fire on repeat commit.
    let v1 = SceneImageView()
    host.views[1] = v1
    snap.nodes[1] = ExactSceneNode(node: 1, generation: 1)
    snap.setSource(1, kind: 2, source: "star")
    host.imageFace(1)
    check(host.eventLog.isEmpty, "load event must not fire synchronously inside imageFace/apply")
    pump()
    check(host.eventLog.count == 1, "expected 1 load event after star loaded, got \(host.eventLog.count)")
    check(host.eventLog[0].0 == 1 && host.eventLog[0].1 == 1 && host.eventLog[0].3 == .load, "wrong target/kind for star")
    check(host.eventLog[0].4 >= 1, "reportImageSizes should flush before load event")

    // Repeat imageFace with unchanged source -> must NOT re-fire.
    host.imageFace(1)
    pump()
    check(host.eventLog.count == 1, "unchanged source must not re-fire load event")

    let original = v1.image
    let gray = (1...255).map { UInt32($0) }.first { nativeSymbolInk($0) == .systemGray }!
    snap.styles[1] = ExactSceneImageStyle(symbol_ink: gray)
    host.imageFace(1)
    check(v1.tintColor == .systemGray, "system symbol ink became transparent")
    snap.styles[1] = ExactSceneImageStyle(symbol_rendering: SceneKernelSymbolRendering.palette.rawValue,
      palette_count: 2, palette_1_light: .max, palette_1_dark: .max, palette_2_role: gray)
    host.imageFace(1)
    check(v1.preferredSymbolConfiguration != nil, "unchanged source missed palette")
    snap.setSource(99, kind: 1, source: "photo")
    var ids: [UInt32] = [100, 99, 1]
    let configured = host.buttonSymbol(snap, &ids)?.1
    check(ids == [100, 99], "button consumed an ordinary image as a symbol")
    let initialPaint = v1.preferredSymbolConfiguration
    snap.styles[1]?.palette_2_role = 0
    snap.styles[1]?.palette_2_light = 0xff0000ff
    snap.styles[1]?.palette_2_dark = 0xff0000ff
    host.imageFace(1)
    let changedPaint = v1.preferredSymbolConfiguration
    check(changedPaint != nil && changedPaint != initialPaint, "palette-only update missed")
    ids = [100, 1]
    check(host.buttonSymbol(snap, &ids)?.1.configuration != configured?.configuration,
      "button kept previous palette")
    snap.styles[1] = nil
    host.imageFace(1)
    ids = [100, 1]
    let plain = host.buttonSymbol(snap, &ids)?.1
    check(configured != nil && plain != nil && configured?.configuration != plain?.configuration,
      "button lost its configured symbol")
    check(v1.image === original && v1.preferredSymbolConfiguration == nil && v1.tintColor != .systemGray,
      "symbol kept stale paint or reloaded its source")
    pump()
    check(host.eventLog.count == 1, "a paint change triggered a second load")

    // The host measures the same symbol it draws. A font change is not a new source.
    let heavy = UIFont.systemFont(ofSize: 24, weight: .black)
    for font: UIFont? in [UIFont.systemFont(ofSize: 48),
      UIFont.systemFont(ofSize: 24, weight: .medium),
      heavy, nil] {
      snap.onlyWeight = font == heavy
      snap.fonts[1] = font
      let config = font.map { UIImage.SymbolConfiguration(font: $0) }
      let expected = UIImage(systemName: "star", withConfiguration: config)!
      host.imageFace(1)
      pump()
      check(v1.image?.size == expected.size, "standalone symbol ignored its font")
      check(v1.image?.configuration == expected.configuration, "symbol weight or size was stale")
      let report = host.sizeReports.last!.first!
      check(report.1 == Float(expected.size.width) && report.2 == Float(expected.size.height),
        "natural dimensions disagree with UIKit")
      let reports = host.sizeReports.count
      host.imageFace(1)
      pump()
      check(host.sizeReports.count == reports, "unchanged symbol repeated its measurement")
      check(host.eventLog.count == 1, "changing only the font reloaded the symbol")
    }

    // 2. Source change to another valid symbol -> fires once for the new source.
    snap.setSource(1, kind: 2, source: "heart")
    host.imageFace(1)
    pump()
    check(host.eventLog.count == 2, "source change to heart must fire load once, got \(host.eventLog.count)")

    // 3. A missing symbol is a failure. An explicit clear is silent.
    snap.setSource(1, kind: 2, source: "exact.nonexistent.symbol.zzzz")
    host.imageFace(1)
    check(host.eventLog.count == 2, "error must be deferred")
    pump()
    check(host.eventLog.count == 3 && host.eventLog.last?.3 == .imageerror,
      "missing symbol must deliver one error")
    host.imageFace(1)
    pump()
    check(host.eventLog.count == 3, "repaint repeated an image error")

    snap.setSource(1, kind: 0, source: "")
    host.imageFace(1)
    pump()
    check(host.eventLog.count == 3, "clearing the source must not fire either event")

    // Switching back to a valid source after failure/empty -> fires load again.
    snap.setSource(1, kind: 2, source: "heart")
    host.imageFace(1)
    pump()
    check(host.eventLog.count == 4 && host.eventLog.last?.3 == .load, "reloading heart after failure must fire load, got \(host.eventLog.count)")

    // 4a. Stale source fence: source mutates before async flush -> dropped.
    let v2 = SceneImageView()
    host.views[2] = v2
    snap.nodes[2] = ExactSceneNode(node: 2, generation: 1)
    snap.setSource(2, kind: 2, source: "star")
    host.imageFace(2)
    snap.setSource(2, kind: 2, source: "bolt")
    pump()
    check(!host.eventLog.contains { $0.0 == 2 }, "stale source load must be dropped")

    // 4b. Stale generation fence: generation advances before async flush -> dropped.
    let v3 = SceneImageView()
    host.views[3] = v3
    snap.nodes[3] = ExactSceneNode(node: 3, generation: 1)
    snap.setSource(3, kind: 2, source: "star")
    host.imageFace(3)
    snap.nodes[3] = ExactSceneNode(node: 3, generation: 2)
    pump()
    check(!host.eventLog.contains { $0.0 == 3 }, "stale generation load must be dropped")

    // 4c. Replaced view fence: views[4] replaced before async flush -> dropped.
    let v4 = SceneImageView()
    host.views[4] = v4
    snap.nodes[4] = ExactSceneNode(node: 4, generation: 1)
    snap.setSource(4, kind: 2, source: "star")
    host.imageFace(4)
    host.views[4] = SceneImageView()
    pump()
    check(!host.eventLog.contains { $0.0 == 4 }, "replaced view load must be dropped")

    // 4d. Recycled view reset: resetting node 1 allows the same source to fire again.
    host.resetRecycledImage(1, v1)
    host.imageFace(1)
    pump()
    check(host.eventLog.count == 5, "recycled image reset must allow load to fire again")

    // 5. Row-raster reportNaturalImageSize (no mounted SceneImageView): fires once, ignores nil/zero.
    snap.nodes[5] = ExactSceneNode(node: 5, generation: 7)
    snap.setSource(5, kind: 1, source: "thumb.png")
    host.reportNaturalImageSize(id: 5, generation: 7, kind: 1, source: "thumb.png", size: nil)
    host.reportNaturalImageSize(id: 5, generation: 7, kind: 1, source: "thumb.png", size: .zero)
    pump()
    check(!host.eventLog.contains { $0.0 == 5 }, "nil/zero natural size must not fire load")
    host.reportNaturalImageSize(
      id: 5, generation: 7, kind: 1, source: "thumb.png", size: CGSize(width: 64, height: 64))
    pump()
    check(
      host.eventLog.filter { $0.0 == 5 && $0.1 == 7 && $0.3 == .load }.count == 1,
      "row-raster natural size must fire load once")
    // Duplicate report for same generation/source must not re-fire.
    host.reportNaturalImageSize(
      id: 5, generation: 7, kind: 1, source: "thumb.png", size: CGSize(width: 64, height: 64))
    pump()
    check(
      host.eventLog.filter { $0.0 == 5 }.count == 1,
      "duplicate row-raster report must not re-fire load")

    // Row-raster source cycle: a -> failure (nil on another source) -> a fires again.
    snap.setSource(5, kind: 1, source: "broken.png")
    host.reportNaturalImageSize(id: 5, generation: 7, kind: 1, source: "broken.png", size: nil)
    snap.setSource(5, kind: 1, source: "thumb.png")
    host.reportNaturalImageSize(
      id: 5, generation: 7, kind: 1, source: "thumb.png", size: CGSize(width: 64, height: 64))
    pump()
    check(
      host.eventLog.filter { $0.0 == 5 }.count == 2,
      "row-raster source cycling back to thumb.png after failure must fire load again")

    // Replacing a missing image before delivery drops its stale error.
    let broken = SceneImageView()
    host.views[13] = broken
    snap.nodes[13] = ExactSceneNode(node: 13, generation: 2)
    snap.setSource(13, kind: 2, source: "exact.nonexistent.symbol.zzzz")
    host.imageFace(13)
    snap.setSource(13, kind: 2, source: "star")
    host.imageFace(13)
    pump()
    let replaced = host.eventLog.filter { $0.0 == 13 }
    check(replaced.count == 1 && replaced.first?.3 == .load, "stale error replaced load")

    snap.nodes[14] = ExactSceneNode(node: 14, generation: 1)
    snap.setSource(14, kind: 1, source: "missing.png")
    host.reportImageFailure(id: 14, generation: 1, kind: 1, source: "old.png")
    pump()
    check(!host.eventLog.contains { $0.0 == 14 }, "stale raster error")
    host.reportImageFailure(id: 14, generation: 1, kind: 1, source: "missing.png")
    pump()
    let failed = host.eventLog.filter { $0.0 == 14 }
    check(failed.count == 1 && failed.first?.3 == .imageerror, "missing raster error")

    // A real asynchronous bundle miss takes the same path as a failed transfer.
    let asset = SceneImageView()
    host.views[15] = asset
    snap.nodes[15] = ExactSceneNode(node: 15, generation: 1)
    snap.setSource(15, kind: 1, source: "no-such-bundled-image.png")
    let sizeCount = host.sizeReports.count
    host.imageFace(15)
    let deadline = Date().addingTimeInterval(5)
    while !host.eventLog.contains(where: { $0.0 == 15 }) && Date() < deadline { pump() }
    let result = host.eventLog.filter { $0.0 == 15 }
    check(result.count == 1 && result.first?.3 == .imageerror, "missing asset must deliver an error")
    check(host.sizeReports.count == sizeCount, "failed asset published a size")

    // A queued failure cannot follow the slot to a replacement view.
    host.views[16] = SceneImageView()
    snap.nodes[16] = ExactSceneNode(node: 16, generation: 1)
    snap.setSource(16, kind: 2, source: "exact.nonexistent.symbol.zzzz")
    host.imageFace(16)
    host.views[16] = SceneImageView()
    pump()
    check(!host.eventLog.contains { $0.0 == 16 }, "failure reached a replacement view")

    // Canonical equivalents can address distinct sources. Both misses must reach the handler.
    host.views[17] = SceneImageView()
    snap.nodes[17] = ExactSceneNode(node: 17, generation: 1)
    for name in ["missing.café", "missing.cafe\u{301}"] {
      snap.setSource(17, kind: 2, source: name)
      host.imageFace(17)
      pump()
    }
    check(host.eventLog.filter { $0.0 == 17 && $0.3 == .imageerror }.count == 2,
      "byte-distinct sources shared an image request")

    // 6. Detach on session close clears pending loads.
    let v6 = SceneImageView()
    host.views[6] = v6
    snap.nodes[6] = ExactSceneNode(node: 6, generation: 1)
    snap.setSource(6, kind: 2, source: "star")
    host.imageFace(6)
    closeImageLoadHost(host)
    pump()
    check(!host.eventLog.contains { $0.0 == 6 }, "closeImageLoadHost must cancel pending load")

    // 7a. Two images finishing in the same turn where handler #1 advances snapshot revision:
    //     image #2 MUST be delivered with the updated revision (not the stale initial revision).
    snap.header.revision = 10
    let v7 = SceneImageView()
    let v8 = SceneImageView()
    host.views[7] = v7
    host.views[8] = v8
    snap.nodes[7] = ExactSceneNode(node: 7, generation: 1)
    snap.nodes[8] = ExactSceneNode(node: 8, generation: 1)
    snap.setSource(7, kind: 2, source: "star")
    snap.setSource(8, kind: 2, source: "heart")
    host.onRunPosted = { node, _ in
      if node == 7 { snap.header.revision = 11 }
    }
    host.imageFace(7)
    host.imageFace(8)
    pump()
    let ev7 = host.eventLog.filter { $0.0 == 7 }
    let ev8 = host.eventLog.filter { $0.0 == 8 }
    check(ev7.count == 1 && ev7[0].2 == 10, "image 7 must deliver at revision 10, got \(ev7)")
    check(
      ev8.count == 1 && ev8[0].2 == 11,
      "image 8 must deliver at updated revision 11 after image 7 advanced revision, got \(ev8)")

    // 7b. Two images finishing in the same turn where handler #1 mutates image #2's source:
    //     image #2's stale load MUST be fenced and dropped.
    snap.header.revision = 20
    let v9 = SceneImageView()
    let v10 = SceneImageView()
    host.views[9] = v9
    host.views[10] = v10
    snap.nodes[9] = ExactSceneNode(node: 9, generation: 1)
    snap.nodes[10] = ExactSceneNode(node: 10, generation: 1)
    snap.setSource(9, kind: 2, source: "star")
    snap.setSource(10, kind: 2, source: "heart")
    host.onRunPosted = { node, _ in
      if node == 9 {
        snap.header.revision = 21
        snap.setSource(10, kind: 2, source: "bolt")
      }
    }
    host.imageFace(9)
    host.imageFace(10)
    pump()
    host.onRunPosted = nil
    let ev9 = host.eventLog.filter { $0.0 == 9 }
    let ev10 = host.eventLog.filter { $0.0 == 10 }
    check(ev9.count == 1 && ev9[0].2 == 20, "image 9 must deliver at revision 20, got \(ev9)")
    check(ev10.isEmpty, "image 10 stale load after image 9 mutated its source must be dropped, got \(ev10)")

    // 7c. Pending load parks while acknowledgement != nil and fires at settled revision on resume.
    snap.header.revision = 30
    let v11 = SceneImageView()
    host.views[11] = v11
    snap.nodes[11] = ExactSceneNode(node: 11, generation: 1)
    snap.setSource(11, kind: 2, source: "star")
    host.acknowledgement = CFRunLoopObserverCreateWithHandler(
      nil, CFRunLoopActivity.beforeWaiting.rawValue, false, 0
    ) { _, _ in }
    host.imageFace(11)
    pump()
    check(
      host.eventLog.filter { $0.0 == 11 }.isEmpty,
      "pending load must stay parked while acknowledgement != nil")
    host.acknowledgement = nil
    snap.header.revision = 31
    resumeImageLoadHost(host)
    pump()
    let ev11 = host.eventLog.filter { $0.0 == 11 }
    check(
      ev11.count == 1 && ev11[0].2 == 31,
      "resumeImageLoadHost must deliver parked load at settled revision 31, got \(ev11)")

    if #available(iOS 26, *) {
      let owner = UIViewController()
      let window = UIWindow(frame: host.bounds)
      owner.view = host
      window.rootViewController = owner
      window.isHidden = false
      defer { window.isHidden = true }
      let box = CGRect(x: 10, y: 40, width: 320, height: 160)
      let hero = SceneImageView(frame: box)
      host.addSubview(hero)
      host.views[12] = hero
      snap.nodes[12] = ExactSceneNode(node: 12, generation: 1)
      snap.names[12] = "Photo"
      snap.setSource(12, kind: 2, source: "star")
      host.imageFace(12)
      let symbol = hero.image!
      let bitmap = UIGraphicsImageRenderer(size: CGSize(width: 400, height: 100)).image { ctx in
        UIColor.red.setFill()
        ctx.fill(CGRect(x: 0, y: 0, width: 400, height: 100))
      }
      hero.displayedImage = bitmap
      snap.styles[12] = ExactSceneImageStyle(fit: 3, extend: 9)
      host.imageFace(12)
      let bg = hero.subviews.compactMap { $0 as? UIBackgroundExtensionView }.first!
      let photo = bg.contentView as! UIImageView
      hero.preferredSymbolConfiguration = initialPaint
      check(photo.preferredSymbolConfiguration == initialPaint, "edge image missed paint")
      hero.preferredSymbolConfiguration = changedPaint
      check(photo.preferredSymbolConfiguration == changedPaint, "edge image kept old palette")
      for height: CGFloat in [40, 20, 0] {
        owner.additionalSafeAreaInsets = UIEdgeInsets(top: height, left: 10, bottom: 5, right: 17)
        window.layoutIfNeeded()
        host.layoutIfNeeded()
        check(hero.frame == box && hero.convert(photo.bounds, from: photo) == hero.bounds, "sharp box moved")
        let top = host.safeAreaInsets.top, left = host.safeAreaInsets.left
        check(top >= height && left >= 10, "owner safe area")
        check(hero.image == nil, "two image owners can paint the same photo after a fold")
        check(bg.frame == CGRect(x: -left, y: -top, width: 320 + left, height: 160 + top), "edge bands \(bg.frame)")
        check(photo.image === bitmap && resolvedSceneImage(hero) === bitmap, "replaced decoded bitmap")
        let shared = renderSharePicture(hero)
        check(shared.size == box.size && shared.scale == hero.traitCollection.displayScale,
          "share the sharp box at display scale")
        let thumbnail = sharePreview(shared)
        check(thumbnail.cgImage?.width == 192 && thumbnail.cgImage?.height == 96,
          "preview preserves the crop without a full-size transfer")
        let sample = CGContext(data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
          space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        sample.draw(shared.cgImage!, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        let pixel = sample.data!.assumingMemoryBound(to: UInt8.self)
        check(pixel[0] > 240 && pixel[1] < 15 && pixel[2] < 15 && pixel[3] > 240,
          "shared photo is blank or includes extended bands")
        check(photo.contentMode == .scaleAspectFill && photo.clipsToBounds && !hero.clipsToBounds, "crop")
        check(!bg.isUserInteractionEnabled && bg.accessibilityElementsHidden && hero.accessibilityLabel == "Photo", "extra target")
      }
      hero.displayedImage = symbol
      window.layoutIfNeeded()
      check(hero.convert(photo.bounds, from: photo) == hero.bounds, "symbol alignment changed crop")
      hero.displayedImage = bitmap
      let scroll = UIScrollView(frame: host.bounds.offsetBy(dx: 0, dy: 12))
      scroll.contentSize = CGSize(width: 390, height: 1800)
      host.addSubview(scroll)
      scroll.addSubview(hero)
      owner.additionalSafeAreaInsets = UIEdgeInsets(top: 36, left: 0, bottom: 0, right: 0)
      for y: CGFloat in [-36, 20, 120] {
        scroll.contentOffset.y = y
        window.layoutIfNeeded()
        let edge = hero.subviews.compactMap { $0 as? UIBackgroundExtensionView }.first!
        let sharp = edge.contentView as! UIImageView
        check(sharp.preferredSymbolConfiguration == changedPaint, "edge remount lost palette")
        check(hero.frame == box && hero.convert(sharp.bounds, from: sharp) == hero.bounds, "scroll changed crop")
        check(scroll.safeAreaInsets.top == host.safeAreaInsets.top - 12 && edge.frame.minY == -scroll.safeAreaInsets.top, "scroll changed local band")
      }
      hero.preferredSymbolConfiguration = nil
      let moved = hero.subviews.compactMap { $0 as? UIBackgroundExtensionView }.first!
      check((moved.contentView as! UIImageView).preferredSymbolConfiguration == nil, "edge palette not cleared")
      let container = UIView(frame: host.bounds)
      scroll.addSubview(container)
      container.addSubview(hero)
      window.layoutIfNeeded()
      let insetScroll = UIScrollView(frame: host.bounds.offsetBy(dx: 0, dy: 22))
      host.addSubview(insetScroll)
      insetScroll.addSubview(container)
      for height: CGFloat in [36, 48] {
        owner.additionalSafeAreaInsets.top = height
        window.layoutIfNeeded()
        let edge = hero.subviews.compactMap { $0 as? UIBackgroundExtensionView }.first!
        let sharp = edge.contentView as! UIImageView
        check(hero.frame == box && sharp.image === bitmap && hero.convert(sharp.bounds, from: sharp) == hero.bounds, "moved subtree changed crop")
        check(insetScroll.safeAreaInsets.top == host.safeAreaInsets.top - 22 && edge.frame.minY == -insetScroll.safeAreaInsets.top, "reparented subtree kept old band")
      }
      snap.styles[12] = nil
      host.imageFace(12)
      check(hero.subviews.isEmpty && hero.image === bitmap, "removing extension lost image")
      hero.imageEdges = 2
      hero.resetRecycledImage()
      check(hero.image == nil && hero.imageEdges == 0 && hero.subviews.isEmpty, "recycled edge")
    }
    print("IMAGE_LOAD_RUNTIME_PASSED")
    exit(0)
  }
}
"#;

#[test]
#[ignore = "runs production and seeded hosts on a dedicated iOS simulator"]
fn image_load_host_dispatches_once_with_stale_fences_and_zero_bytes_when_unused() {
    let sdk = sim_sdk();
    let triple = sim_target();
    let root = repo_root();
    let image_host_src = fs::read_to_string(root.join("apple/swift/ImageHost.swift")).unwrap();
    let image_load_src = fs::read_to_string(root.join("apple/swift/ImageLoad.swift")).unwrap();
    let image_view = root.join("apple/swift/ImageView.swift");
    let image_loader = root.join("apple/swift/ImageLoader.swift");
    let decode_sched = root.join("apple/image-pipeline/ImageDecodeScheduler.swift");
    let disk_cache = root.join("apple/image-pipeline/ImageDiskCache.swift");
    let image_pixels = root.join("apple/image-pipeline/ImagePixels.swift");

    let tmp = tempfile::tempdir().unwrap();
    let stubs_path = tmp.path().join("Stubs.swift");
    fs::write(&stubs_path, COMMON_STUBS_SWIFT).unwrap();

    // P9 verification: compile ImageHost WITHOUT ImageLoad.swift, WITHOUT SceneNativeEvent,
    // WITHOUT nativeInput, with -Osize -whole-module-optimization, and confirm 0 hook symbols.
    let p9_obj = tmp.path().join("ImageHostP9.o");
    let p9_out = Command::new("xcrun")
        .args([
            "swiftc",
            "-parse-as-library",
            "-Osize",
            "-whole-module-optimization",
            "-swift-version",
            "5",
            "-module-name",
            "ExactImageP9",
            "-sdk",
            &sdk,
            "-target",
            &triple,
            "-emit-object",
            "-o",
            p9_obj.to_str().unwrap(),
            stubs_path.to_str().unwrap(),
            root.join("apple/swift/ImageHost.swift").to_str().unwrap(),
            image_view.to_str().unwrap(),
            image_loader.to_str().unwrap(),
            decode_sched.to_str().unwrap(),
            disk_cache.to_str().unwrap(),
            image_pixels.to_str().unwrap(),
        ])
        .output()
        .expect("compile P9 image object");
    assert!(
        p9_out.status.success(),
        "P9 compile without ImageLoad.swift failed:\n{}",
        String::from_utf8_lossy(&p9_out.stderr)
    );
    let nm_out = Command::new("xcrun")
        .args(["nm", "-g", p9_obj.to_str().unwrap()])
        .output()
        .expect("nm P9 object");
    let nm_all = Command::new("xcrun")
        .args(["nm", p9_obj.to_str().unwrap()])
        .output()
        .expect("nm all P9 object");
    let syms = format!(
        "{}\n{}",
        String::from_utf8_lossy(&nm_out.stdout),
        String::from_utf8_lossy(&nm_all.stdout)
    );
    for forbidden in [
        "ImageLoadHost",
        "notifyImageLoadedHook",
        "notifyImageFailedHook",
        "syncImageLoadSourceHook",
        "resetImageLoadHook",
    ] {
        assert!(
            !syms.contains(forbidden),
            "P9 violation: unused image-load symbol `{forbidden}` linked into non-load image build"
        );
    }

    // Compile helper for runtime simulator binary.
    let compile = |dir: &Path, host_src: &str, load_src: &str, name: &str| -> PathBuf {
        let host_path = dir.join(format!("{name}_ImageHost.swift"));
        let load_path = dir.join(format!("{name}_ImageLoad.swift"));
        let harness_path = dir.join(format!("{name}_Harness.swift"));
        let bin_path = dir.join(name);
        fs::write(&host_path, host_src).unwrap();
        fs::write(&load_path, load_src).unwrap();
        fs::write(
            &harness_path,
            format!(
                "{}\n{}\n{}",
                exact_scene_images::SYMBOL_INK_SWIFT,
                include_str!("../../image-pipeline/SymbolPaint.swift"),
                IMAGE_LOAD_HARNESS_SWIFT
            ),
        )
        .unwrap();
        let out = Command::new("xcrun")
            .args([
                "swiftc",
                "-parse-as-library",
                "-swift-version",
                "5",
                "-sdk",
                &sdk,
                "-target",
                &triple,
                stubs_path.to_str().unwrap(),
                host_path.to_str().unwrap(),
                load_path.to_str().unwrap(),
                image_view.to_str().unwrap(),
                image_loader.to_str().unwrap(),
                decode_sched.to_str().unwrap(),
                disk_cache.to_str().unwrap(),
                image_pixels.to_str().unwrap(),
                root.join("apple/swift/Share.swift").to_str().unwrap(),
                root.join("apple/swift/ShareRequest.swift")
                    .to_str()
                    .unwrap(),
                root.join("apple/image-pipeline/ImageEdges.swift")
                    .to_str()
                    .unwrap(),
                harness_path.to_str().unwrap(),
                "-o",
                bin_path.to_str().unwrap(),
            ])
            .output()
            .expect("compile image load harness");
        assert!(
            out.status.success(),
            "swiftc failed for {name}:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        bin_path
    };

    let bin = compile(
        tmp.path(),
        &image_host_src,
        &image_load_src,
        "image_load_fix",
    );

    // W1 seed 1: dropping notifyImageLoadedHook from ImageHost.swift must fail.
    let seeded_no_hook = image_host_src.replacen(
        "notifyImageLoadedHook(self, id, n.generation, view.loadedKind, source, view)",
        "",
        1,
    );
    assert_ne!(seeded_no_hook, image_host_src, "W1 hook anchor must exist");
    let bin_no_hook = compile(
        tmp.path(),
        &seeded_no_hook,
        &image_load_src,
        "image_load_seeded_no_hook",
    );

    // W1 seed 2: dropping the stale source fence in ImageLoad.swift must fail.
    let seeded_stale = image_load_src.replacen(
        "sessionView.currentImageSource(applied, id)",
        "entry.identity.source",
        1,
    );
    assert_ne!(
        seeded_stale, image_load_src,
        "W1 stale source anchor must exist"
    );
    let bin_stale = compile(
        tmp.path(),
        &image_host_src,
        &seeded_stale,
        "image_load_seeded_stale",
    );

    let swapped = image_load_src.replace(
        "sessionView.postImageResult(applied, id, entry.event)",
        "sessionView.postImageResult(applied, id, .load)",
    );
    assert_ne!(swapped, image_load_src);
    let bin_swapped = compile(
        tmp.path(),
        &image_host_src,
        &swapped,
        "image_load_seeded_wrong_result",
    );

    let sim = Simulator::fresh_named("image-load").expect("owned simulator");

    let run = |path: &Path| {
        Command::new("xcrun")
            .args(["simctl", "spawn", &sim.id, path.to_str().unwrap()])
            .output()
            .expect("simctl spawn")
    };

    let res = run(&bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("IMAGE_LOAD_RUNTIME_PASSED"),
        "image_load test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );

    let res_no_hook = run(&bin_no_hook);
    assert!(
        !res_no_hook.status.success(),
        "W1 seeded ImageHost without notifyImageLoadedHook MUST fail"
    );
    assert!(
        String::from_utf8_lossy(&res_no_hook.stderr).contains("expected 1 load event"),
        "unexpected no-hook stderr: {}",
        String::from_utf8_lossy(&res_no_hook.stderr)
    );

    let wrong = run(&bin_swapped);
    assert!(!wrong.status.success());
    let stderr = String::from_utf8_lossy(&wrong.stderr);
    assert!(
        stderr.contains("missing symbol must deliver one error"),
        "{stderr}"
    );

    let res_stale = run(&bin_stale);
    assert!(
        !res_stale.status.success(),
        "W1 seeded ImageLoad without stale source fence MUST fail"
    );
    assert!(
        String::from_utf8_lossy(&res_stale.stderr).contains("stale source load must be dropped"),
        "unexpected stale-fence stderr: {}",
        String::from_utf8_lossy(&res_stale.stderr)
    );
}
