/// Supply samples at the gesture input boundary and let the UIKit presenter own the layers.
pub(crate) fn swift() -> String {
    let input = r#"@MainActor @inline(__always)
private func cancelFoldAnimations<T: UIView>(_: T, _: CALayer, verticalOnly: Bool) {}
@MainActor @inline(__always)
private func syncFoldGestureDrag<T: AnyObject>(_: T, _: AnyObject, height: CGFloat) {}
@MainActor @inline(__always)
private func cancelFoldGestureHeight<T: AnyObject>(_: T, _: UIView, _: CALayer?) {}
@MainActor @inline(__always)
private func clearFoldGestureDrag<T: AnyObject>(_: T, _: AnyObject) {}

extension SessionView {
    func reorderPaintLayer(_ id: UInt32) -> CALayer? { layers[id] }
}

final class GestureShadow: CALayer {
    var draws = 0
    override func display() { draws += 1 }
}

@MainActor final class GestureInput {
    weak var sessionView: SessionView?
    let shadow = GestureShadow()
    var raw: GestureInput? { self }
    // Gesture transaction
    func releaseTouches(ownedBy: GestureProbe, cancelAt: Double) {}
    func unregister(_ bridge: GestureProbe) {}
}

@MainActor final class GestureProbe {
    let hostSession = GestureInput()
    let nodeId: UInt64
    let targetDepth: UInt32 = 0
    weak var view: UIView?
    var visual: UIView? { view }
    weak var paintLayer: CALayer?
    var handoffScroll: UIScrollView?
    var dragOriginCenter: CGPoint?
    var lastTime = 0.0, currentTy = 0.0, reorderOffsetY = 0.0
    init(_ host: SessionView, _ id: UInt32) {
        nodeId = UInt64(id)
        view = host.views[id]
        paintLayer = host.reorderPaintLayer(id)
        hostSession.sessionView = host
    }

    var values: [Double] = [0, 0, 2, -45, 0.5, -1]
    func exact_gesture_sample_transform(_ host: GestureInput, _ id: UInt64, _ now: Double,
                                        _ sample: inout [Double]) -> Bool {
        sample = values
        return false
    }
    func syncGestureShadow(_ host: GestureInput, _ id: UInt64, _ pose: CATransform3D) {
        host.shadow.setNeedsDisplay()
        guard id == nodeId, !CommandLine.arguments.contains("--omit-gesture-shadow") else { return }
        host.shadow.transform = pose
    }
    // Gesture presenter
}
"#;
    let bridge = include_str!("../../../swift/GestureBridge.swift");
    let section =
        |start: &str, end: &str| &bridge[bridge.find(start).unwrap()..bridge.find(end).unwrap()];
    let transaction = section("  fileprivate func noAnim(", "  func rejectReorderHold(");
    let presenter = section(
        "  private func setVisual(",
        "  private func ancestorHitChain(",
    );
    input
        .replace("// Gesture transaction", transaction)
        .replace("// Gesture presenter", presenter)
}
