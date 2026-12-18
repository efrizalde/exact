import Foundation
import QuartzCore

#if os(macOS)
  import AppKit
  public typealias ExactNativeView = NSView
#else
  import UIKit
  public typealias ExactNativeView = UIView
#endif

public enum ExactNativeAction {
  case activate, controlchange, hoverenter, hoverleave, focus, blur, key, submit, load, message
}

/// Cancellation handle for frame and timer subscriptions owned by a native module session.
public final class ExactTicket: @unchecked Sendable {
  private let lock = NSLock()
  private var onStop: (@Sendable () -> Void)?

  // Invalidate synchronously. Device cleanup can wait for the main actor.
  fileprivate var active: Bool {
    lock.withLock { onStop != nil }
  }

  init(_ onStop: @escaping @Sendable () -> Void) {
    self.onStop = onStop
  }

  public func stop() {
    let cancel = lock.withLock {
      defer { onStop = nil }
      return onStop
    }
    cancel?()
  }

  deinit {
    stop()
  }
}

/// Frame tick delivered to `ExactModuleContext.frames(_:)`.
public struct ExactFrameTick {
  public let now: Double
  public let dt: Double
}

/// Session-scoped timing and scheduling surface passed to `ExactModule` (`P12`: zero process globals).
@MainActor
public final class ExactModuleContext {
  weak var services: AnyObject?
  #if os(macOS)
    public weak var displayView: NSView?
  #endif
  private final class DisplayTarget: NSObject {
    weak var owner: ExactModuleContext?
    @MainActor @objc func step(_ link: CADisplayLink) {
      owner?.fireFrames(timestamp: link.timestamp)
    }
  }

  private var nextId: UInt64 = 1
  private var frameCallbacks: [UInt64: (ExactFrameTick) -> Void] = [:]
  private var timers: [UInt64: Timer] = [:]
  private var displayLink: CADisplayLink?
  private var displayTarget: DisplayTarget?
  private var lastTimestamp: Double = 0
  private var closed = false

  public init() {}

  public func frames(_ body: @escaping (ExactFrameTick) -> Void) -> ExactTicket {
    guard !closed else { return ExactTicket {} }
    let id = nextId
    nextId &+= 1
    let ticket = ExactTicket { [weak self] in
      Task { @MainActor [weak self] in self?.removeFrame(id) }
    }
    frameCallbacks[id] = { [weak ticket] tick in
      if ticket?.active == true { body(tick) }
    }
    ensureDisplayLink()
    return ticket
  }

  public func after(_ ms: Double, _ body: @escaping @MainActor @Sendable () -> Void) -> ExactTicket
  {
    guard !closed else { return ExactTicket {} }
    let id = nextId
    nextId &+= 1
    let delay = max(0, ms) / 1000.0
    let ticket = ExactTicket { [weak self] in
      Task { @MainActor [weak self] in self?.timers.removeValue(forKey: id)?.invalidate() }
    }
    timers[id] = Timer.scheduledTimer(withTimeInterval: delay, repeats: false) {
      [weak self, weak ticket] _ in
      Task { @MainActor [weak self, weak ticket] in
        guard let self, !self.closed,
          self.timers.removeValue(forKey: id) != nil,
          ticket?.active == true
        else { return }
        body()
      }
    }
    return ticket
  }

  public func close() {
    closed = true
    frameCallbacks.removeAll()
    displayLink?.invalidate()
    displayLink = nil
    displayTarget = nil
    for timer in timers.values { timer.invalidate() }
    timers.removeAll()
  }

  private func ensureDisplayLink() {
    guard displayLink == nil, !frameCallbacks.isEmpty else { return }
    let target = DisplayTarget()
    target.owner = self
    #if os(macOS)
      let selector = #selector(DisplayTarget.step(_:))
      guard
        let link = displayView?.displayLink(target: target, selector: selector)
          ?? NSScreen.main?.displayLink(target: target, selector: selector)
      else { return }
    #else
      let link = CADisplayLink(target: target, selector: #selector(DisplayTarget.step(_:)))
    #endif
    link.add(to: .main, forMode: .common)
    displayTarget = target
    displayLink = link
    lastTimestamp = 0
  }

  private func removeFrame(_ id: UInt64) {
    frameCallbacks.removeValue(forKey: id)
    if frameCallbacks.isEmpty {
      displayLink?.invalidate()
      displayLink = nil
      displayTarget = nil
      lastTimestamp = 0
    }
  }

  private func fireFrames(timestamp: Double) {
    guard !closed else { return }
    let nowMs = timestamp * 1000.0
    let dtMs = lastTimestamp == 0 ? 0.0 : max(0.0, (timestamp - lastTimestamp) * 1000.0)
    lastTimestamp = timestamp
    let tick = ExactFrameTick(now: nowMs, dt: dtMs)
    for id in frameCallbacks.keys {
      guard !closed else { return }
      frameCallbacks[id]?(tick)
    }
  }
}

/// Asynchronous reply channel for `ExactModule.later(_:reply:)`.
public final class ExactReply {
  private let lock = NSLock()
  private var completion: ((Result<[String: Any], Error>) -> Void)?

  public init(_ completion: @escaping (Result<[String: Any], Error>) -> Void) {
    self.completion = completion
  }

  public func send(_ value: [String: Any]) {
    let finish: ((Result<[String: Any], Error>) -> Void)?
    lock.lock()
    finish = completion
    completion = nil
    lock.unlock()
    finish?(.success(value))
  }

  public func fail(_ message: String) {
    let finish: ((Result<[String: Any], Error>) -> Void)?
    lock.lock()
    finish = completion
    completion = nil
    lock.unlock()
    finish?(
      .failure(
        NSError(
          domain: "ExactModule", code: 1,
          userInfo: [NSLocalizedDescriptionKey: message]
        )))
  }
}

/// Event emitter passed to each `ExactNativeInstance` (`contract/reference/docs/recipes/native-views.md`).
@MainActor
public final class ExactNativeEvents {
  private let emit: (ExactNativeAction, String) -> Void
  private let onIntrinsicSize: (CGSize) -> Void

  public init(
    emit: @escaping (ExactNativeAction, String) -> Void,
    onIntrinsicSize: @escaping (CGSize) -> Void
  ) {
    self.emit = emit
    self.onIntrinsicSize = onIntrinsicSize
  }

  public func press() { emit(.activate, "") }
  public func change(_ value: String) { emit(.controlchange, value) }
  public func hover(_ over: Bool) { emit(over ? .hoverenter : .hoverleave, "") }
  public func focus() { emit(.focus, "") }
  public func blur() { emit(.blur, "") }
  public func key(_ chord: String) { emit(.key, chord) }
  public func submit() { emit(.submit, "") }
  public func load() { emit(.load, "") }
  public func message(_ text: String) { emit(.message, text) }

  public func event(_ name: String, _ args: [Any] = []) throws {
    let bytes = try JSONSerialization.data(withJSONObject: ["exact:event": name, "args": args])
    message(String(decoding: bytes, as: UTF8.self))
  }
  public func event(_ name: String, encoded payload: Data) throws {
    try event(name, [JSONSerialization.jsonObject(with: payload, options: [.fragmentsAllowed])])
  }

  public func intrinsicSize(_ size: CGSize) { onIntrinsicSize(size) }
}

/// Base class for an app-owned native view instance.
@MainActor
open class ExactNativeInstance {
  public let events: ExactNativeEvents

  public init(events: ExactNativeEvents) {
    self.events = events
  }

  open var view: ExactNativeView {
    fatalError("ExactNativeInstance subclasses must override var view")
  }

  #if !os(macOS)
    /// UIKit can resize the container with its parent between scene layouts.
    /// The native view itself always fills the container.
    open var containerAutoresizingMask: UIView.AutoresizingMask { [] }
  #endif

  public static func encodeProps(_ props: [String: String], structured: Set<String>) throws -> Data
  {
    var values: [String: Any] = props
    for name in structured {
      if let text = props[name] {
        values[name] = try JSONSerialization.jsonObject(
          with: Data(text.utf8), options: [.fragmentsAllowed])
      }
    }
    return try JSONSerialization.data(withJSONObject: values)
  }

  open func setProps(_ props: [String: String]) throws {}
  open func command(_ name: String, args: [String: Any]) throws {
    throw NSError(
      domain: "ExactNativeInstance", code: 1,
      userInfo: [NSLocalizedDescriptionKey: "Unsupported command \(name)"])
  }
  open func destroy() {}
}

/// Factory registering one custom hyphenated tag on an `ExactModule`.
@MainActor
public final class ExactNativeFactory {
  public let firstFrame: Bool
  private let builder:
    (ExactModule, [String: String], ExactNativeEvents) throws -> ExactNativeInstance

  public init<M: ExactModule>(
    for _: M.Type,
    firstFrame: Bool = false,
    _ make: @escaping (M, [String: String], ExactNativeEvents) throws -> ExactNativeInstance
  ) {
    self.firstFrame = firstFrame
    self.builder = { module, props, events in
      guard let typed = module as? M else {
        throw NSError(domain: "ExactNativeFactory", code: 1)
      }
      return try make(typed, props, events)
    }
  }

  public func create(
    module: ExactModule,
    props: [String: String],
    events: ExactNativeEvents
  ) throws -> ExactNativeInstance {
    try builder(module, props, events)
  }
}

/// One provider instance per package and session.
@MainActor
open class ExactModule {
  public let context: ExactModuleContext

  public required init(context: ExactModuleContext) {
    self.context = context
  }

  open class var views: [String: ExactNativeFactory] { [:] }

  open func call(_ request: [String: Any]) throws -> [String: Any] {
    [:]
  }

  open func later(_ request: [String: Any], reply: ExactReply) {
    do {
      reply.send(try call(request))
    } catch {
      reply.fail(error.localizedDescription)
    }
  }

  open func destroy() {}
}
