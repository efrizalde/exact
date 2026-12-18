import CoreGraphics
import Foundation
import ImageIO

enum ImagePixels {
  static let encodedLimit = 16 * 1024 * 1024

  // ImageIO limits the longest edge. For a crop the short edge must
  // still cover the box. The requested size already includes display scale.
  static func longestEdge(_ natural: CGSize, pixels: CGSize, fit: UInt32) -> CGFloat {
    let longest = max(natural.width, natural.height)
    if fit == 4 { return longest }
    let x = pixels.width / natural.width
    let y = pixels.height / natural.height
    let factor = fit == 2 || fit == 5 ? min(x, y) : max(x, y)
    return max(1, ceil(longest * min(1, factor)))
  }

  static func decode(
    _ data: Data, pixels: CGSize, fit: UInt32, allowFullImage: Bool = false
  ) throws -> (CGImage, CGSize) {
    let source = CGImageSourceCreateWithData(
      data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary)
    return try decode(source, allowFullImage: allowFullImage) {
      longestEdge($0, pixels: pixels, fit: fit)
    }
  }

  static func decode(
    _ source: CGImageSource?, allowFullImage: Bool = false, limit: (CGSize) -> CGFloat
  ) throws -> (CGImage, CGSize) {
    guard let source,
      let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
      let width = props[kCGImagePropertyPixelWidth] as? CGFloat,
      let height = props[kCGImagePropertyPixelHeight] as? CGFloat, width > 0, height > 0
    else {
      throw NSError(domain: "image header cannot be decoded", code: 1)
    }
    let orientation = (props[kCGImagePropertyOrientation] as? Int) ?? 1
    let natural =
      orientation >= 5 ? CGSize(width: height, height: width) : CGSize(width: width, height: height)
    guard
      let cg = CGImageSourceCreateThumbnailAtIndex(
        source, 0,
        [
          kCGImageSourceCreateThumbnailFromImageAlways: true,
          kCGImageSourceCreateThumbnailWithTransform: true,
          kCGImageSourceShouldCacheImmediately: true,
          kCGImageSourceThumbnailMaxPixelSize: limit(natural),
        ] as CFDictionary)
        ?? (allowFullImage ? CGImageSourceCreateImageAtIndex(source, 0, nil) : nil)
    else {
      throw NSError(domain: "image pixels cannot be decoded", code: 1)
    }
    return (cg, natural)
  }

  // An `app:/data/…`, `app:/cache/…` or `app:/tmp/…` source names a file the app keeps under
  // one of its own roots (LLP 1069.002 D7), read up to the size of a network image. `root` maps
  // a root's name to a directory the system has and the path under it. On iOS the roots are in
  // the app's container. On macOS they are in the folders named by the bundle identifier, where
  // the host keeps the app's other state: Application Support, Caches and the temporary
  // directory. Paths are literal filesystem components. Split on bytes so a combining mark
  // cannot hide a separator.
  static func appFile(_ name: String, root: (String) -> (base: String, under: String)?) throws
    -> Data
  {
    let parts = name.utf8.split(separator: UInt8(ascii: "/"), omittingEmptySubsequences: false)
      .map { String(decoding: $0, as: UTF8.self) }
    guard parts.count >= 3, parts[0] == "app:",
      !name.utf8.contains(0), !name.utf8.contains(UInt8(ascii: "\\")),
      !name.utf8.contains(UInt8(ascii: "%")),
      parts.dropFirst(2).allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." }),
      let root = root(parts[1])
    else { throw CocoaError(.fileReadInvalidFileName) }

    // Resolve a system alias such as /var before opening anything under the root.
    guard let base = realpath(root.base, nil) else {
      throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
    }
    let dir = String(cString: base) + root.under
    free(base)
    let path = dir + parts.dropFirst(2).joined(separator: "/")
    guard let resolved = realpath(path, nil) else {
      throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
    }
    defer { free(resolved) }
    guard String(cString: resolved).utf8.starts(with: dir.utf8) else {
      throw CocoaError(.fileReadNoPermission)
    }
    // A component can change after realpath. Refuse links throughout the open and hand ImageIO
    // bytes from that descriptor so it never reopens a mutable path.
    let fd = open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW_ANY | O_NONBLOCK)
    guard fd >= 0 else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
    let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
    defer { try? file.close() }
    var info = stat()
    guard fstat(fd, &info) == 0, info.st_mode & mode_t(S_IFMT) == mode_t(S_IFREG),
      info.st_size > 0, info.st_size <= encodedLimit,
      let data = try file.read(upToCount: Int(info.st_size)), data.count == Int(info.st_size)
    else { throw CocoaError(.fileReadCorruptFile) }
    return data
  }
}
