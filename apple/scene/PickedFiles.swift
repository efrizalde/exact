import Foundation
import UniformTypeIdentifiers

// The document picker hands us temporary copies. Finish the entire selection
// before exposing any of it to Contract. Never put a provider URL in an event.
struct PickedFiles: Sendable {
  let directory: URL
  let payload: String

  static func types(_ accept: String) -> [UTType] {
    let types: [UTType] = accept.split(separator: ",").compactMap { part in
      let token = part.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
      switch token {
      case "*/*": return .data
      case "image/*": return .image
      case "video/*": return .movie
      case "audio/*": return .audio
      default:
        if token.hasPrefix(".") { return UTType(filenameExtension: String(token.dropFirst())) }
        return UTType(mimeType: token)
      }
    }
    return types.isEmpty ? [.data] : types
  }

  static func copy(_ urls: [URL], under root: URL) throws -> Self {
    guard !urls.isEmpty else { throw CocoaError(.fileReadUnknown) }
    let manager = FileManager.default
    let key = UUID().uuidString
    let directory = root.appendingPathComponent("picked").appendingPathComponent(key)
    try manager.createDirectory(at: directory, withIntermediateDirectories: true)
    do {
      var fields: [String] = []
      for (index, url) in urls.enumerated() {
        let attributes = try url.resourceValues(forKeys: [
          .isRegularFileKey, .isSymbolicLinkKey, .contentTypeKey,
        ])
        guard attributes.isRegularFile == true, attributes.isSymbolicLink != true else {
          throw CocoaError(.fileReadUnsupportedScheme)
        }
        let destination = directory.appendingPathComponent(String(index))
        try manager.copyItem(at: url, to: destination)
        let stored = try destination.resourceValues(forKeys: [.fileSizeKey])
        guard let size = stored.fileSize else { throw CocoaError(.fileReadUnknown) }
        let mime = attributes.contentType?.preferredMIMEType ?? "application/octet-stream"
        fields += ["app:/tmp/picked/\(key)/\(index)", url.lastPathComponent, mime, String(size)]
      }
      return Self(directory: directory, payload: fields.joined(separator: "\0"))
    } catch {
      try? manager.removeItem(at: directory)
      throw error
    }
  }
}
