import Compression
import CryptoKit
import Foundation

private func frameLength(_ raw: UnsafeRawBufferPointer) -> Int? {
  guard raw.count > 16, raw.starts(with: "EXACTZ1\0".utf8) else { return nil }
  let length = UInt64(littleEndian: raw.loadUnaligned(fromByteOffset: 8, as: UInt64.self))
  return (1...(512 * 1024 * 1024)).contains(length) ? Int(length) : nil
}

private func decompressPlan(_ raw: UnsafeRawBufferPointer, length: Int) -> NSData? {
  // A full destination can mean truncation. Leave space for one extra byte.
  let capacity = length + 1
  guard let buffer = mmap(nil, capacity, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0),
    buffer != MAP_FAILED
  else { return nil }
  let out = buffer.bindMemory(to: UInt8.self, capacity: capacity)
  let bytes = raw.bindMemory(to: UInt8.self)
  let count = compression_decode_buffer(
    out, capacity, bytes.baseAddress! + 16, bytes.count - 16, nil, COMPRESSION_LZFSE)
  guard count == length, UnsafeBufferPointer(start: out, count: count).starts(with: "EXPL".utf8),
    mprotect(buffer, capacity, PROT_READ) == 0
  else {
    munmap(buffer, capacity)
    return nil
  }
  return NSData(bytesNoCopy: buffer, length: length) { address, _ in
    munmap(address, capacity)
  }
}

private func matchesPlan(_ data: NSData, digest: String) -> Bool {
  withExtendedLifetime(data) {
    let bytes = UnsafeRawBufferPointer(start: data.bytes, count: data.length)
    return SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined() == digest
  }
}

private func mapVerifiedPlan(at url: URL, length: Int, digest: String) -> NSData? {
  var st = stat()
  guard lstat(url.path, &st) == 0, (st.st_mode & S_IFMT) == S_IFREG, st.st_size == off_t(length),
    st.st_mode & 0o222 == 0,
    let mapped = try? NSData(contentsOf: url, options: .mappedIfSafe), mapped.length == length,
    matchesPlan(mapped, digest: digest)
  else { return nil }
  return mapped
}

private func writeReadOnlyPlan(_ decoded: NSData, to cacheURL: URL) -> Bool {
  let dir = cacheURL.deletingLastPathComponent()
  let tmp = dir.appendingPathComponent(UUID().uuidString)
  do {
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    try decoded.write(to: tmp, options: .withoutOverwriting)
  } catch {
    return false
  }
  guard chmod(tmp.path, 0o444) == 0, rename(tmp.path, cacheURL.path) == 0 else {
    unlink(tmp.path)
    return false
  }
  return true
}

private func planCacheDirectory() -> URL? {
  guard let id = Bundle.main.bundleIdentifier, !id.isEmpty, !id.contains("/"), !id.contains(".."),
    let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
  else { return nil }
  return caches.appendingPathComponent(id, isDirectory: true)
}

func loadBundledPlan(_ rawData: NSData, cacheDirectory: URL? = nil, digest: String? = nil)
  -> NSData?
{
  withExtendedLifetime(rawData) {
    let raw = UnsafeRawBufferPointer(start: rawData.bytes, count: rawData.length)
    if raw.starts(with: "EXPL".utf8) { return rawData }
    guard let length = frameLength(raw),
      let expected = digest ?? Bundle.main.infoDictionary?["ExactPlanSHA256"] as? String
    else { return nil }
    // Replace one file per bundle. Running versions keep their own inode.
    let url = (cacheDirectory ?? planCacheDirectory())?.appendingPathComponent("exact-plan.expl")
    if let url, let mapped = mapVerifiedPlan(at: url, length: length, digest: expected) {
      return mapped
    }
    return autoreleasepool {
      guard let decoded = decompressPlan(raw, length: length),
        matchesPlan(decoded, digest: expected)
      else { return nil }
      guard let url, writeReadOnlyPlan(decoded, to: url) else { return decoded }
      return mapVerifiedPlan(at: url, length: length, digest: expected) ?? decoded
    }
  }
}

func withDecodedPlanBytes<T>(_ data: Data, _ body: (UnsafeBufferPointer<UInt8>) -> T?) -> T? {
  data.withUnsafeBytes { raw in
    if raw.starts(with: "EXPL".utf8) { return body(raw.bindMemory(to: UInt8.self)) }
    return autoreleasepool {
      guard let length = frameLength(raw), let decoded = decompressPlan(raw, length: length)
      else { return nil }
      return withExtendedLifetime(decoded) {
        body(UnsafeRawBufferPointer(start: decoded.bytes, count: length).bindMemory(to: UInt8.self))
      }
    }
  }
}
