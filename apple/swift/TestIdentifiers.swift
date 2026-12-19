import UIKit

struct TestIdentifiers {
  #if RESIDENT
    let selected: Bool =
      ((try? loadBundledPlan()).map {
        $0.withUnsafeBytes {
          exact_session_plan_flags($0.bindMemory(to: UInt8.self).baseAddress, $0.count)
        }
      } ?? 0) & 16 != 0
  #endif
  var cursor: OpaquePointer?
  var slots: [UInt32: UInt32] = [:]
  var names: [UInt32: (slot: UInt32, value: String)] = [:]
  #if !ACCESSIBILITY
    var markers: [UInt32: (generation: UInt32, element: UIAccessibilityElement)] = [:]

    mutating func clearMarker(_ id: UInt32) {
      if !markers.isEmpty { markers[id] = nil }
    }
  #else
    @inline(__always) func clearMarker(_ id: UInt32) {}
  #endif
}

extension SessionView {
  func testIdentifier(_ id: UInt32) -> String? { testIdentifiers.names[id]?.value }

  func projectBackTestIdentifier(_ id: UInt32, native: Bool) {
    views[id]?.accessibilityIdentifier = native ? nil : testIdentifier(id)
  }

  private func viewTestIdentifier(_ id: UInt32, _ identifier: String?) -> String? {
    #if NAV_CHROME
      if chromeOwnsBackTestIdentifier(id) { return nil }
    #endif
    return identifier
  }

  func adoptRecycledTestIdentifier(_ id: UInt32, _ view: UIView) {
    view.accessibilityIdentifier = viewTestIdentifier(id, testIdentifier(id))
  }

  func updateTestIdentifier(_ id: UInt32) {
    let published = testIdentifier(id)
    #if ALERTS
      dialogues.setTestIdentifier(id, published)
    #endif
    #if NAV_CHROME
      updateChromeBarItemTestIdentifier(id, published)
    #endif
    updateTabBarTestIdentifierHook(self, id, published)
    guard let view = views[id] else { return }
    let identifier = viewTestIdentifier(id, published)
    guard view.accessibilityIdentifier != identifier else { return }
    view.accessibilityIdentifier = identifier
    if identifier == nil && snapshot?.role(id) == SceneRole.none {
      setContainerElements(view, nil, forAutomation: true)
    }
  }

  func syncTestIdentifiers(_ session: UnsafeMutableRawPointer) {
    #if RESIDENT
      guard testIdentifiers.selected else { return }
    #endif
    let cursor = exact_session_identifiers(
      session, testIdentifiers.cursor, Unmanaged.passUnretained(self).toOpaque()
    ) {
      context, slot, id, bytes, count in
      let host = Unmanaged<SessionView>.fromOpaque(context!).takeUnretainedValue()
      host.receiveTestIdentifier(slot, id, bytes, count)
    }
    testIdentifiers.cursor = cursor
  }
  private func receiveTestIdentifier(
    _ slot: UInt32, _ id: UInt32, _ bytes: UnsafePointer<UInt8>?, _ count: Int
  ) {
    let previous =
      bytes == nil
      ? testIdentifiers.slots.removeValue(forKey: slot)
      : testIdentifiers.slots.updateValue(id, forKey: slot)
    if let previous, previous != id || bytes == nil, testIdentifiers.names[previous]?.slot == slot {
      testIdentifiers.names[previous] = nil
      testIdentifiers.clearMarker(previous)
      updateTestIdentifier(previous)
    }
    guard let bytes else { return }
    testIdentifiers.names[id] = (
      slot, String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
    )
    updateTestIdentifier(id)
  }
  private func isPublishedUntaggedContainer(_ view: UIView) -> Bool {
    guard let id = UInt32(exactly: view.tag), views[id] === view, let role = snapshot?.role(id)
    else { return false }
    return role == .list || role == .listitem
  }
  func setAutomationElements(
    _ container: NSObject, _ children: @autoclosure () -> [Any]?, modal: NSObject? = nil
  ) {
    setContainerElements(container, children(), forAutomation: true, modal: modal)
  }

  func setContainerElements(
    _ container: NSObject, _ children: [Any]?, forAutomation: Bool, modal: NSObject? = nil
  ) {
    if !forAutomation {
      container.accessibilityElements = children
    } else if #available(iOS 17.0, *) {
      container.automationElements = children.map {
        if let view = container as? UIView { return containerAutomationList(view, $0) }
        return viewlessAutomationList(
          self as UIView, container, $0, modal: modal, publishes: isPublishedUntaggedContainer)
      }
    }
  }
  /// UIKit's automation tree can include a container without adding a VoiceOver stop.
  func identifiedContainer(_ id: UInt32, forAutomation: Bool, children: () -> [Any]) -> [Any]? {
    guard forAutomation, #available(iOS 17.0, *) else { return nil }
    guard let identifier = testIdentifier(id) else { return nil }
    if let view = views[id] {
      testIdentifiers.clearMarker(id)
      return [view] + children()
    }
    #if ACCESSIBILITY
      guard let element = accessObject(id) else { return nil }
    #else
      guard let node = snapshot?.node(id), let (parent, frame) = placement(id) else { return nil }
      // UIKit can read an entry after releasing the array that published it.
      let element: UIAccessibilityElement
      if let held = testIdentifiers.markers[id], held.generation == node.generation {
        element = held.element
        element.accessibilityContainer = parent
      } else {
        element = UIAccessibilityElement(accessibilityContainer: parent)
        testIdentifiers.markers[id] = (node.generation, element)
      }
      element.accessibilityFrameInContainerSpace =
        frame.origin.x.isFinite && frame.origin.y.isFinite && frame.size.width.isFinite
          && frame.size.height.isFinite ? frame : .zero
    #endif
    element.accessibilityIdentifier = identifier
    element.accessibilityLabel = ""
    element.accessibilityTraits = []
    element.accessibilityValue = nil
    element.accessibilityContainerType = .none
    element.accessibilityViewIsModal = false
    element.accessibilityElements = nil
    element.automationElements = nil
    element.isAccessibilityElement = true
    // UIKit tests earlier entries first. A viewless page can cover all of its controls.
    return children() + [element]
  }
}
@MainActor
func accessibilityContainerView(_ object: NSObject) -> UIView? {
  var current: Any? = object
  var seen = Set<ObjectIdentifier>()
  while let element = current as? UIAccessibilityElement,
    seen.insert(ObjectIdentifier(element)).inserted
  {
    current = element.accessibilityContainer
  }
  return current as? UIView
}
private func updateTabBarTestIdentifierHook(_: some UIView, _: UInt32, _: String?) {}
@available(iOS 17.0, *)
@MainActor
@inline(__always)
private func containerAutomationList<T: UIView>(_: T, _ elements: [Any]) -> [Any] { elements }
@available(iOS 17.0, *)
@MainActor
@inline(__always)
private func viewlessAutomationList<T: UIView>(
  _: T,
  _: NSObject,
  _ elements: [Any],
  modal _: NSObject? = nil,
  publishes _: @MainActor (UIView) -> Bool = { _ in false }
) -> [Any] {
  elements
}
