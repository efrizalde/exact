#[path = "../appearance/gesture.rs"]
mod gesture;
#[path = "gesture_motion.rs"]
mod gesture_motion;
#[path = "probe_round3.rs"]
mod round3;

use super::repo_root;
use exact_apple_tool::simulator::Simulator;
use exact_scene::motion::{encode_base64_wire, encode_wire, WireAnim, WireEasing, WireStop};
use std::fs;
use std::process::Command;

fn sim_sdk() -> String {
    let out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("xcrun --sdk iphonesimulator --show-sdk-path");
    assert!(out.status.success(), "missing iphonesimulator SDK");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn sim_target() -> String {
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    format!("{arch}-apple-ios16.0-simulator")
}

fn wire(enter: &[WireAnim], exit: &[WireAnim]) -> String {
    encode_base64_wire(enter, exit).expect("encode valid EXKA wire")
}

fn op_stop(offset: f32, opacity: f32) -> WireStop {
    WireStop {
        offset,
        easing: None,
        opacity: Some(opacity),
        translate: None,
        scale: None,
        rotate: None,
        background: None,
    }
}

fn anim_op(
    name: &str,
    duration_ms: f32,
    delay_ms: f32,
    iterations: f32,
    direction: u8,
    fill_mode: u8,
    paused: bool,
    from: f32,
    to: f32,
) -> WireAnim {
    WireAnim {
        name: name.into(),
        duration_ms,
        delay_ms,
        iterations,
        infinite: false,
        paused,
        direction,
        fill_mode,
        easing: WireEasing::Linear,
        stops: vec![op_stop(0.0, from), op_stop(1.0, to)],
    }
}

pub(crate) fn run_ios_simulator_motion_host_probe() {
    let gesture_input = gesture::swift();
    let gesture_hooks = include_str!("../../../motion/GestureMotion.swift");
    let gesture_checks = gesture_motion::checks();
    let enter_wire = wire(
        &[WireAnim {
            name: "onboardingIn".into(),
            duration_ms: 400.0,
            delay_ms: 120.0,
            iterations: 1.0,
            infinite: false,
            paused: false,
            direction: 0,
            fill_mode: 3, // both
            easing: WireEasing::EaseOut,
            stops: vec![
                WireStop {
                    offset: 0.0,
                    easing: None,
                    opacity: Some(0.0),
                    translate: Some([0.0, 12.0, 0.0, 0.0]),
                    scale: None,
                    rotate: None,
                    background: None,
                },
                WireStop {
                    offset: 1.0,
                    easing: None,
                    opacity: Some(1.0),
                    translate: Some([0.0, 0.0, 0.0, 0.0]),
                    scale: None,
                    rotate: None,
                    background: None,
                },
            ],
        }],
        &[],
    );

    let exit_wire = wire(
        &[],
        &[WireAnim {
            name: "fadeOut".into(),
            duration_ms: 80.0,
            delay_ms: 0.0,
            iterations: 1.0,
            infinite: false,
            paused: false,
            direction: 0,
            fill_mode: 1, // forwards
            easing: WireEasing::EaseIn,
            stops: vec![
                WireStop {
                    offset: 0.0,
                    easing: None,
                    opacity: Some(1.0),
                    translate: None,
                    scale: Some(1.0),
                    rotate: None,
                    background: None,
                },
                WireStop {
                    offset: 1.0,
                    easing: None,
                    opacity: Some(0.0),
                    translate: None,
                    scale: Some(0.9),
                    rotate: None,
                    background: None,
                },
            ],
        }],
    );

    let exit_bg_wire = wire(
        &[],
        &[WireAnim {
            name: "bgExit".into(),
            duration_ms: 80.0,
            delay_ms: 0.0,
            iterations: 1.0,
            infinite: false,
            paused: false,
            direction: 0,
            fill_mode: 1,
            easing: WireEasing::Linear,
            stops: vec![
                WireStop {
                    offset: 0.0,
                    easing: None,
                    opacity: None,
                    translate: None,
                    scale: None,
                    rotate: None,
                    background: Some([0xff00_00ff, 0xff00_00ff]),
                },
                WireStop {
                    offset: 1.0,
                    easing: None,
                    opacity: None,
                    translate: None,
                    scale: None,
                    rotate: None,
                    background: Some([0x00ff_00ff, 0x00ff_00ff]),
                },
            ],
        }],
    );

    let spin_wire = wire(
        &[WireAnim {
            name: "spinPulse".into(),
            duration_ms: 600.0,
            delay_ms: 0.0,
            iterations: 0.0,
            infinite: true,
            paused: false,
            direction: 2, // alternate
            fill_mode: 0,
            easing: WireEasing::CubicBezier {
                x1: 0.2,
                y1: 0.0,
                x2: 0.0,
                y2: 1.0,
            },
            stops: vec![
                WireStop {
                    offset: 0.0,
                    easing: None,
                    opacity: None,
                    translate: None,
                    scale: Some(0.9),
                    rotate: Some(0.0),
                    background: Some([0xff00_00ff, 0x00ff_00ff]),
                },
                WireStop {
                    offset: 1.0,
                    easing: None,
                    opacity: None,
                    translate: None,
                    scale: Some(1.1),
                    rotate: Some(180.0),
                    background: Some([0x0000_ffff, 0xffff_00ff]),
                },
            ],
        }],
        &[],
    );

    let huge_iter_wire = wire(
        &[anim_op(
            "hugeIter", 100.0, 0.0, 1e20, 2, 1, false, 0.25, 0.9,
        )],
        &[],
    );
    let frac_iter_wire = wire(
        &[anim_op("fracIter", 200.0, 0.0, 1.5, 0, 1, false, 0.0, 1.0)],
        &[],
    );
    let zero_iter_wire = wire(
        &[anim_op("zeroIter", 200.0, 0.0, 0.0, 0, 1, false, 0.35, 1.0)],
        &[],
    );
    let neg_delay_active_wire = wire(
        &[anim_op(
            "negDelayActive",
            500.0,
            -200.0,
            1.0,
            0,
            1,
            false,
            0.0,
            1.0,
        )],
        &[],
    );
    let neg_delay_expired_wire = wire(
        &[anim_op(
            "negDelayExpired",
            200.0,
            -500.0,
            1.0,
            0,
            1,
            false,
            0.1,
            0.65,
        )],
        &[],
    );

    let rev_ease_in_wire = wire(
        &[WireAnim {
            name: "revEaseIn".into(),
            duration_ms: 400.0,
            delay_ms: 0.0,
            iterations: 1.0,
            infinite: false,
            paused: false,
            direction: 1, // reverse
            fill_mode: 0,
            easing: WireEasing::EaseIn,
            stops: vec![
                WireStop {
                    offset: 0.0,
                    easing: None,
                    opacity: Some(0.0),
                    translate: Some([0.0, 20.0, 0.0, 0.0]),
                    scale: None,
                    rotate: None,
                    background: None,
                },
                WireStop {
                    offset: 1.0,
                    easing: None,
                    opacity: Some(1.0),
                    translate: Some([0.0, 0.0, 0.0, 0.0]),
                    scale: None,
                    rotate: None,
                    background: None,
                },
            ],
        }],
        &[],
    );

    let paused_wire = wire(
        &[WireAnim {
            name: "pausedMid".into(),
            duration_ms: 400.0,
            delay_ms: -200.0,
            iterations: 1.0,
            infinite: false,
            paused: true,
            direction: 0,
            fill_mode: 0,
            easing: WireEasing::Linear,
            stops: vec![
                WireStop {
                    offset: 0.0,
                    easing: None,
                    opacity: Some(0.2),
                    translate: Some([0.0, 10.0, 0.0, 0.0]),
                    scale: None,
                    rotate: None,
                    background: None,
                },
                WireStop {
                    offset: 1.0,
                    easing: None,
                    opacity: Some(0.8),
                    translate: Some([0.0, 30.0, 0.0, 0.0]),
                    scale: None,
                    rotate: None,
                    background: None,
                },
            ],
        }],
        &[],
    );

    // Round-2 regression fixtures:
    // 6A: short forwards enter (30ms, 0.2 -> 0.8) for press-down reentrancy check
    let short_forwards_wire = wire(
        &[anim_op(
            "shortForwards",
            30.0,
            0.0,
            1.0,
            0,
            1,
            false,
            0.2,
            0.8,
        )],
        &[],
    );
    // 6B: %-translate forwards enter (0% -> 50% width) for completed resize without replay
    let pct_translate_wire = wire(
        &[WireAnim {
            name: "pctSlide".into(),
            duration_ms: 100.0,
            delay_ms: 0.0,
            iterations: 1.0,
            infinite: false,
            paused: false,
            direction: 0,
            fill_mode: 1,
            easing: WireEasing::Linear,
            stops: vec![
                WireStop {
                    offset: 0.0,
                    easing: None,
                    opacity: None,
                    translate: Some([0.0, 0.0, 0.0, 0.0]),
                    scale: None,
                    rotate: None,
                    background: None,
                },
                WireStop {
                    offset: 1.0,
                    easing: None,
                    opacity: None,
                    translate: Some([0.0, 0.0, 50.0, 0.0]),
                    scale: None,
                    rotate: None,
                    background: None,
                },
            ],
        }],
        &[],
    );
    // 7A: declaration-order completion (spec 0 slow -> 0.4, spec 1 fast -> 0.9)
    let decl_order_wire = wire(
        &[
            anim_op("slowA", 300.0, 0.0, 1.0, 0, 1, false, 0.0, 0.4),
            anim_op("fastB", 100.0, 0.0, 1.0, 0, 1, false, 0.0, 0.9),
        ],
        &[],
    );
    // 7B: premultiplied RGBA white -> transparent at 1.5 iterations (p = 0.5 -> 0xffffff80)
    let premul_bg_wire = wire(
        &[WireAnim {
            name: "whiteToClear".into(),
            duration_ms: 200.0,
            delay_ms: 0.0,
            iterations: 1.5,
            infinite: false,
            paused: false,
            direction: 0,
            fill_mode: 1,
            easing: WireEasing::Linear,
            stops: vec![
                WireStop {
                    offset: 0.0,
                    easing: None,
                    opacity: None,
                    translate: None,
                    scale: None,
                    rotate: None,
                    background: Some([0xffff_ffff, 0xffff_ffff]),
                },
                WireStop {
                    offset: 1.0,
                    easing: None,
                    opacity: None,
                    translate: None,
                    scale: None,
                    rotate: None,
                    background: Some([0x0000_0000, 0x0000_0000]),
                },
            ],
        }],
        &[],
    );
    // 7C: zero-duration / zero-iteration with positive delay
    let zero_dur_delay_both_wire = wire(
        &[anim_op("zdBoth", 0.0, 120.0, 1.0, 0, 3, false, 0.2, 0.8)],
        &[],
    );
    let zero_dur_delay_fwd_wire = wire(
        &[anim_op("zdFwd", 0.0, 120.0, 1.0, 0, 1, false, 0.2, 0.8)],
        &[],
    );
    let zero_iter_delay_fwd_wire = wire(
        &[anim_op("ziFwd", 200.0, 120.0, 0.0, 0, 1, false, 0.35, 1.0)],
        &[],
    );
    let zero_dur_delay_back_wire = wire(
        &[anim_op("zdBack", 0.0, 120.0, 1.0, 0, 2, false, 0.2, 0.8)],
        &[],
    );
    // 7D: pause / resume preserving elapsed progress
    let pause_toggle_running_wire = wire(
        &[anim_op(
            "pauseToggle",
            400.0,
            0.0,
            1.0,
            0,
            1,
            false,
            0.0,
            1.0,
        )],
        &[],
    );
    let pause_toggle_paused_wire = wire(
        &[anim_op(
            "pauseToggle",
            400.0,
            0.0,
            1.0,
            0,
            1,
            true,
            0.0,
            1.0,
        )],
        &[],
    );

    let valid_raw = encode_wire(
        &[anim_op("ok", 200.0, 0.0, 1.0, 0, 1, false, 0.0, 1.0)],
        &[],
    )
    .unwrap();

    // Build malformed byte buffers to verify Swift MotionWire.decodeBytes fails closed.
    let mut bad_entry_flags = valid_raw.clone();
    bad_entry_flags[25] |= 0x04;
    let mut bad_dir = valid_raw.clone();
    bad_dir[23] = 4;
    let mut bad_fill = valid_raw.clone();
    bad_fill[24] = 4;
    let mut bad_prop_mask = valid_raw.clone();
    bad_prop_mask[33] |= 0x20;
    let mut bad_neg_dur = valid_raw.clone();
    bad_neg_dur[11..15].copy_from_slice(&(-1.0f32).to_le_bytes());
    let mut bad_nan_iter = valid_raw.clone();
    bad_nan_iter[19..23].copy_from_slice(&f32::NAN.to_le_bytes());
    let mut bad_unsorted = valid_raw.clone();
    bad_unsorted[28..32].copy_from_slice(&(0.8f32).to_le_bytes());
    bad_unsorted[38..42].copy_from_slice(&(0.2f32).to_le_bytes());
    let mut bad_trailing = valid_raw.clone();
    bad_trailing.push(0x99);
    let round3_checks = round3::swift_checks();
    let exit_checks = include_str!("ExitSnapshots.swift");

    let harness = format!(
        r#"import Foundation
import QuartzCore
import UIKit

enum SceneTable: UInt32 {{
  case paint = 1
  case effect = 2
  case transform = 3
  case pressfeedback = 4
  case keyframeanim = 5
  case gesture = 6
}}

struct ExactSceneNode {{
  var node: UInt32
  var generation: UInt32
  var width: Float
  var height: Float
}}

struct ExactScenePaint {{
  var node: UInt32
  var background_light: UInt32
  var background_dark: UInt32
}}

struct ExactSceneEffect {{
  var node: UInt32
  var opacity: Float
}}

struct ExactSceneTransform {{
  var node: UInt32
  var tx: Float
  var ty: Float
  var tx_pct: Float
  var ty_pct: Float
  var tz: Float
  var scale: Float = 1
  var angle: Float = 0
  var axis_x: Float = 0
  var axis_y: Float = 0
  var axis_z: Float = 1
}}

struct ExactSceneGesture {{
  var target_depth: UInt32 = 0
  var tx: Float = 0
  var ty: Float = 0
  var scale: Float = 1
  var rotate: Float = 0
}}

struct ExactScenePressFeedback {{
  var node: UInt32
  var opacity: Float
  var scale: Float
  var bg_light: UInt32
  var bg_dark: UInt32
  var flags: UInt32
}}

struct ExactSceneKeyframeAnim {{
  var node: UInt32
  var flags: UInt32
}}

struct ExactSceneRemoval {{
  var key: UInt64
  var table: UInt32
}}

protocol SceneRevision {{
  var transforms: [ExactSceneTransform] {{ get }}
  var removals: [ExactSceneRemoval] {{ get }}
}}

struct MockRevision: SceneRevision {{
  var transforms: [ExactSceneTransform] = []
  var removals: [ExactSceneRemoval] = []
}}

func suppressLayerActions(_ layer: CALayer) {{
  layer.actions = [
    "position": NSNull(),
    "bounds": NSNull(),
    "transform": NSNull(),
    "backgroundColor": NSNull(),
    "opacity": NSNull(),
  ]
}}

func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {{
  var count = 0
  guard let ptr = read(&count), count > 0 else {{ return "" }}
  return String(decoding: UnsafeBufferPointer(start: ptr, count: count), as: UTF8.self)
}}

@MainActor
final class Snapshot {{
  var nodes: [UInt32: ExactSceneNode] = [:]
  var parents: [UInt32: Int64] = [:]
  var paints: [UInt32: ExactScenePaint] = [:]
  var effects: [UInt32: ExactSceneEffect] = [:]
  var transforms: [UInt32: ExactSceneTransform] = [:]
  var gestures: [UInt32: ExactSceneGesture] = [:]
  var pressFeedback: [UInt32: ExactScenePressFeedback] = [:]
  var keyframeAnims: [UInt32: ExactSceneKeyframeAnim] = [:]
  var keyframeWires: [UInt32: [UInt8]] = [:]

  var raw: UnsafeRawPointer {{
    UnsafeRawPointer(Unmanaged.passUnretained(self).toOpaque())
  }}

  func node(_ id: UInt32) -> ExactSceneNode? {{ nodes[id] }}
  func parent(_ id: UInt32) -> Int64 {{ parents[id] ?? -1 }}

  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {{
    switch table {{
    case .paint: return paints[id] as? T
    case .effect: return effects[id] as? T
    case .transform: return transforms[id] as? T
    case .gesture: return gestures[id] as? T
    case .pressfeedback: return pressFeedback[id] as? T
    case .keyframeanim: return keyframeAnims[id] as? T
    }}
  }}
}}

@MainActor
func exact_snapshot_side_text(
  _ raw: UnsafeRawPointer?, _ table: UInt32, _ node: UInt64, _ count: UnsafeMutablePointer<Int>?
) -> UnsafePointer<UInt8>? {{
  guard let raw, table == SceneTable.keyframeanim.rawValue else {{
    count?.pointee = 0
    return nil
  }}
  let snap = Unmanaged<Snapshot>.fromOpaque(raw).takeUnretainedValue()
  guard let bytes = snap.keyframeWires[UInt32(node)], !bytes.isEmpty else {{
    count?.pointee = 0
    return nil
  }}
  count?.pointee = bytes.count
  return bytes.withUnsafeBufferPointer {{ $0.baseAddress }}
}}

// A detached page can queue property animations outside the layer's live
// animation dictionary. Only the last submission for each key will replay.
final class DeferredLayer: CALayer {{
  var queued: [String: CAPropertyAnimation] = [:]
  override func add(_ animation: CAAnimation, forKey key: String?) {{
    if let key, key.hasPrefix("exact.keyframe."), let track = animation as? CAPropertyAnimation {{
      queued[key] = track
      if track is CABasicAnimation {{ super.add(animation, forKey: key) }}
    }} else {{
      super.add(animation, forKey: key)
    }}
  }}
}}

final class DeferredView: UIView {{
  override class var layerClass: AnyClass {{ DeferredLayer.self }}
}}

@MainActor
final class SessionView: UIView {{
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var layers: [UInt32: CALayer] = [:]
  var paintCache: [ObjectIdentifier: (ExactScenePaint, CGSize, Int)] = [:]
  var departingLayers: Set<CALayer> = []
  var shadowTransforms: [UInt32: CATransform3D] = [:]
  var pressShadows: [UInt32: CALayer] = [:]
  fileprivate var gesture: GestureProbe?
  var activateCount = 0

  @objc func onActivate(_ sender: UIControl) {{
    activateCount += 1
  }}
}}

{gesture_input}
typealias ExactGestureBridge = GestureProbe
enum GestureSessionHost {{
  @MainActor static func sample(in view: SessionView, for id: UInt32) -> GestureProbe.Sample? {{
    guard let gesture = view.gesture, gesture.nodeId == id else {{ return nil }}
    return gesture.sample(now: CACurrentMediaTime())
  }}
}}
{gesture_hooks}
@MainActor func outerShadowLayers(_ view: SessionView, _ id: UInt32) -> [CALayer] {{
  view.pressShadows[id].map {{ [$0] }} ?? []
}}
@MainActor @inline(__always)
func syncBoxShadowTransformHook(_ view: SessionView, _ id: UInt32, _ transform: CATransform3D) {{
  view.shadowTransforms[id] = transform
  for layer in outerShadowLayers(view, id) {{ layer.transform = transform }}
}}

func check(_ cond: Bool, _ msg: String) {{
  if !cond {{
    fputs("FAIL: \(msg)\n", stderr)
    exit(1)
  }}
}}

func centerPixelRGBA(_ cg: CGImage) -> (UInt8, UInt8, UInt8, UInt8) {{
  var pixel: [UInt8] = [0, 0, 0, 0]
  let cs = CGColorSpaceCreateDeviceRGB()
  let ctx = CGContext(
    data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
    space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
  )!
  ctx.draw(cg, in: CGRect(x: 0, y: 0, width: 1, height: 1))
  return (pixel[0], pixel[1], pixel[2], pixel[3])
}}

@MainActor
func triggerEvent(_ control: UIControl, _ event: UIControl.Event) {{
  var fired = 0
  for target in control.allTargets {{
    for action in control.actions(forTarget: target, forControlEvent: event) ?? [] {{
      _ = (target as AnyObject).perform(Selector(action), with: control)
      fired += 1
    }}
  }}
  check(fired > 0, "expected at least one registered target-action for event \(event.rawValue)")
}}

{exit_checks}
@MainActor
func runProbe() {{
  let enterWire = {enter_wire:?}
  let exitWire = {exit_wire:?}
  let exitBgWire = {exit_bg_wire:?}
  let spinWire = {spin_wire:?}
  let hugeIterWire = {huge_iter_wire:?}
  let fracIterWire = {frac_iter_wire:?}
  let zeroIterWire = {zero_iter_wire:?}
  let negDelayActiveWire = {neg_delay_active_wire:?}
  let negDelayExpiredWire = {neg_delay_expired_wire:?}
  let revEaseInWire = {rev_ease_in_wire:?}
  let pausedWire = {paused_wire:?}
  let shortForwardsWire = {short_forwards_wire:?}
  let pctTranslateWire = {pct_translate_wire:?}
  let declOrderWire = {decl_order_wire:?}
  let premulBgWire = {premul_bg_wire:?}
  let zeroDurDelayBothWire = {zero_dur_delay_both_wire:?}
  let zeroDurDelayFwdWire = {zero_dur_delay_fwd_wire:?}
  let zeroIterDelayFwdWire = {zero_iter_delay_fwd_wire:?}
  let zeroDurDelayBackWire = {zero_dur_delay_back_wire:?}
  let pauseToggleRunningWire = {pause_toggle_running_wire:?}
  let pauseTogglePausedWire = {pause_toggle_paused_wire:?}

  // --- 0. Schema-generated MotionWire fail-closed rejection ---
  let malformedSamples: [(String, [UInt8])] = [
    ("bad_entry_flags", {bad_entry_flags:?}),
    ("bad_dir", {bad_dir:?}),
    ("bad_fill", {bad_fill:?}),
    ("bad_prop_mask", {bad_prop_mask:?}),
    ("bad_neg_dur", {bad_neg_dur:?}),
    ("bad_nan_iter", {bad_nan_iter:?}),
    ("bad_unsorted", {bad_unsorted:?}),
    ("bad_trailing", {bad_trailing:?}),
  ]
  for (label, bytes) in malformedSamples {{
    check(MotionWire.decodeBytes(bytes) == nil, "MotionWire must reject malformed \(label)")
  }}
  check(MotionWire.decode("") == nil, "MotionWire must reject empty wire")
  check(MotionWire.decode("AAAA") == nil, "MotionWire must reject invalid magic")

  let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
  let session = SessionView(frame: window.bounds)
  window.addSubview(session)
  window.makeKeyAndVisible()
  let snap = Snapshot()
  session.snapshot = snap

  for (id, wire, suffix, path) in [
    (UInt32(301), enterWire, "opacity", "opacity"),
    (302, spinWire, "transform.scale", "transform.scale"),
    (303, zeroDurDelayFwdWire, "delay", "zPosition")
  ] {{
    let detached = DeferredView(frame: CGRect(x: 0, y: 0, width: 80, height: 20))
    let backing = detached.layer as! DeferredLayer
    let paint = DeferredLayer()
    session.views[id] = detached
    session.layers[id] = paint
    snap.nodes[id] = ExactSceneNode(node: id, generation: 1, width: 80, height: 20)
    snap.keyframeAnims[id] = ExactSceneKeyframeAnim(node: id, flags: 1)
    snap.keyframeWires[id] = Array(wire.utf8)
    session.syncMotionApply([id])
    let key = "exact.keyframe.0." + suffix
    let targets = suffix == "delay" ? [backing] : [backing, paint]
    for layer in targets {{
      check(layer.queued[key] is CAKeyframeAnimation, "expected a deferred \(path) track")
      check(layer.animation(forKey: key) == nil, "deferred track must be outside the live dictionary")
    }}
    if id == 301 {{
      session.retireMotion(id)
    }} else {{
      session.views[id] = nil
      session.resetRecycledMotionView(id, detached)
    }}
    for layer in targets {{
      let track = layer.queued[key]
      check(track?.keyPath == path && track?.isRemovedOnCompletion == true
        && track?.repeatCount == 0 && (track?.duration ?? 1) < 0.001,
        "retired \(path) must not replay on the next occupant of either layer")
    }}
    let extra = CABasicAnimation(keyPath: "position")
    extra.duration = 1
    paint.add(extra, forKey: "existing")
    session.resetPooledMotionLayer(paint)
    check(paint.animation(forKey: "existing") == nil, "pooling must remove unrelated animations")
    if targets.contains(paint) {{
      check(paint.animation(forKey: key) is CABasicAnimation,
        "pooling must keep the \(path) replacement until the transaction commits")
    }}
    session.views[id] = nil
    session.layers[id] = nil
    snap.nodes[id] = nil
    snap.keyframeAnims[id] = nil
    snap.keyframeWires[id] = nil
  }}

  // --- 1. Tactile Press Feedback + Transform Reapply + Disabled Mid-Press ---
  let btnId: UInt32 = 10
  let control = UIControl(frame: CGRect(x: 20, y: 40, width: 180, height: 48))
  control.tag = Int(btnId)
  control.alpha = 0.8
  control.layer.transform = CATransform3DMakeTranslation(10, 20, 0)
  control.addTarget(session, action: #selector(SessionView.onActivate(_:)), for: .touchUpInside)
  let paintLayer = CALayer()
  suppressLayerActions(paintLayer)
  paintLayer.frame = control.frame
  paintLayer.opacity = 0.8
  paintLayer.transform = CATransform3DMakeTranslation(10, 20, 0)
  paintLayer.backgroundColor = UIColor(red: 1, green: 1, blue: 1, alpha: 1).cgColor
  session.layer.addSublayer(paintLayer)
  session.addSubview(control)
  session.views[btnId] = control
  session.layers[btnId] = paintLayer
  session.paintCache[ObjectIdentifier(paintLayer)] = (
    ExactScenePaint(node: btnId, background_light: 0xffffffff, background_dark: 0x111111ff),
    control.bounds.size, 1
  )

  snap.nodes[btnId] = ExactSceneNode(node: btnId, generation: 1, width: 180, height: 48)
  snap.paints[btnId] = ExactScenePaint(
    node: btnId, background_light: 0xffffffff, background_dark: 0x111111ff
  )
  snap.effects[btnId] = ExactSceneEffect(node: btnId, opacity: 0.8)
  snap.transforms[btnId] = ExactSceneTransform(
    node: btnId, tx: 10, ty: 20, tx_pct: 0, ty_pct: 0, tz: 0
  )
  snap.pressFeedback[btnId] = ExactScenePressFeedback(
    node: btnId,
    opacity: 0.5,
    scale: 0.95,
    bg_light: 0x224466ff,
    bg_dark: 0x664422ff,
    flags: MotionPressFlag.hasOpacity | MotionPressFlag.hasScale | MotionPressFlag.hasBg
  )
  session.syncMotionApply([btnId])

  triggerEvent(control, .touchDown)
  check(abs(control.alpha - 0.4) < 0.01, "press down alpha expected 0.4, got \(control.alpha)")
  check(abs(paintLayer.opacity - 0.4) < 0.01, "press down paintLayer opacity expected 0.4")
  let tDown = control.layer.transform
  check(abs(tDown.m11 - 0.95) < 0.001 && abs(tDown.m41 - 10) < 0.001 && abs(tDown.m42 - 20) < 0.001, "press down must compose scale(0.95) over translate(10, 20)")
  check(session.shadowTransforms[btnId] != nil && abs(session.shadowTransforms[btnId]!.m11 - 0.95) < 0.001, "press down syncs box shadow transform")

  let newTr = ExactSceneTransform(node: btnId, tx: 30, ty: 40, tx_pct: 0, ty_pct: 0, tz: 0)
  snap.transforms[btnId] = newTr
  control.layer.transform = CATransform3DMakeTranslation(30, 40, 0)
  session.reapplyMotionTransforms(MockRevision(transforms: [newTr]))
  let tUpdated = control.layer.transform
  check(abs(tUpdated.m11 - 0.95) < 0.001 && abs(tUpdated.m41 - 30) < 0.001 && abs(tUpdated.m42 - 40) < 0.001, "reapplyMotionTransforms must preserve press scale over updated transform")

  control.isEnabled = false
  session.syncMotionApply([btnId])
  check(abs(control.alpha - 0.8) < 0.01, "disabled mid-press must restore alpha to 0.8, got \(control.alpha)")
  check(abs(control.layer.transform.m11 - 1.0) < 0.001 && abs(control.layer.transform.m41 - 30) < 0.001, "disabled mid-press must restore resting transform")
  control.isEnabled = true
  session.syncMotionApply([btnId])

  triggerEvent(control, .touchDown)
  triggerEvent(control, .touchUpInside)
  check(session.activateCount == 1, "existing touchUpInside activate target must remain intact")
  check(abs(control.alpha - 0.8) < 0.01, "release alpha expected 0.8")

  let turned = ExactSceneTransform(node: btnId, tx: 3, ty: 4, tx_pct: 0, ty_pct: 0, tz: 0, scale: 2, angle: 90)
  snap.transforms[btnId] = turned
  triggerEvent(control, .touchDown)
  let pressed = control.layer.transform
  check(abs(pressed.m11) < 0.001 && abs(pressed.m12 - 1.9) < 0.001 && abs(pressed.m41 - 3) < 0.001,
    "press composes over the current rotation and scale")
  triggerEvent(control, .touchCancel)
  check(abs(control.layer.transform.m12 - 2) < 0.001 && abs(paintLayer.transform.m12 - 2) < 0.001,
    "cancel restores rotation and scale on both layers")
{gesture_checks}
  snap.transforms[btnId] = newTr

  // --- 2. Row Recycling cleans BOTH view.layer AND paintLayer + evicts paintCache ---
  triggerEvent(control, .touchDown)
  session.resetRecycledMotionView(btnId, control)
  check(control.layer.animation(forKey: "exact.press.opacity") == nil, "resetRecycled clears view press anim")
  check(paintLayer.animation(forKey: "exact.press.opacity") == nil, "resetRecycled clears paintLayer press anim")
  check(CATransform3DIsIdentity(paintLayer.transform), "resetRecycled resets paintLayer transform")
  check(paintLayer.opacity == 1.0 && paintLayer.backgroundColor == nil, "resetRecycled resets paintLayer opacity/bg")
  check(session.paintCache[ObjectIdentifier(paintLayer)] == nil, "resetRecycled must evict paintCache for paintLayer")

  // --- 3. Keyframes: enter, P1 no-restart, completion commit + no press shadowing, late paintLayer ---
  let heroId: UInt32 = 20
  let hero = UIControl(frame: CGRect(x: 20, y: 120, width: 240, height: 80))
  hero.tag = Int(heroId)
  session.addSubview(hero)
  session.views[heroId] = hero
  snap.nodes[heroId] = ExactSceneNode(node: heroId, generation: 1, width: 240, height: 80)
  snap.keyframeAnims[heroId] = ExactSceneKeyframeAnim(node: heroId, flags: 1)
  snap.keyframeWires[heroId] = Array(enterWire.utf8)
  snap.pressFeedback[heroId] = ExactScenePressFeedback(
    node: heroId, opacity: 0.5, scale: 1.0, bg_light: 0, bg_dark: 0, flags: MotionPressFlag.hasOpacity
  )

  session.syncMotionApply([heroId])
  let opAnim = hero.layer.animation(forKey: "exact.keyframe.0.opacity") as? CAKeyframeAnimation
  check(opAnim != nil && opAnim!.fillMode == .both && !opAnim!.isRemovedOnCompletion, "enter anim attached with fillMode .both")
  let initialBeginTime = opAnim!.beginTime
  check(initialBeginTime > 0, "positive delay sets beginTime")

  usleep(15_000)
  session.overrideUserInterfaceStyle = .dark
  session.refreshMotionAppearance()
  let opAnimAfter = hero.layer.animation(forKey: "exact.keyframe.0.opacity") as? CAKeyframeAnimation
  check(opAnimAfter != nil && opAnimAfter!.beginTime == initialBeginTime, "P1: dark mode without bg track must not restart animation")
  session.overrideUserInterfaceStyle = .light

  let latePaint = CALayer()
  suppressLayerActions(latePaint)
  latePaint.frame = hero.frame
  session.layers[heroId] = latePaint
  session.syncMotionApply([heroId])
  check(latePaint.animation(forKey: "exact.keyframe.0.opacity") != nil, "late-created paintLayer must receive running keyframe animations")

  let host = MotionHost.attached(to: session)!
  if let animObj = hero.layer.animation(forKey: "exact.keyframe.0.opacity"),
    let delegate = animObj.delegate
  {{
    delegate.animationDidStop?(animObj, finished: true)
  }} else {{
    check(false, "finite forwards/both enter animation must attach completion delegate")
  }}
  check(hero.layer.animation(forKey: "exact.keyframe.0.opacity") == nil, "completed forwards/both animation must remove CAKeyframeAnimation")
  check(latePaint.animation(forKey: "exact.keyframe.0.opacity") == nil, "completed forwards/both animation must remove paintLayer CAKeyframeAnimation")
  check(abs(hero.alpha - 1.0) < 0.01, "completed enter animation committed final opacity 1.0")
  triggerEvent(hero, .touchDown)
  check(abs(hero.alpha - 0.5) < 0.01, "press feedback after completed forwards enter must apply alpha 0.5 without shadowing")
  triggerEvent(hero, .touchUpInside)
  check(abs(hero.alpha - 1.0) < 0.01, "release restores committed opacity")

  snap.effects[heroId] = ExactSceneEffect(node: heroId, opacity: 0.4)
  hero.alpha = 0.4
  session.syncMotionApply([heroId])
  check(abs(hero.alpha - 0.4) < 0.01, "subsequent resting opacity update must supersede completed forwards pose")
  session.layers.removeValue(forKey: heroId)
  snap.pressFeedback.removeValue(forKey: heroId)
  snap.effects.removeValue(forKey: heroId)

  // --- 4. Core Animation & Rust sampler parity ---
  host.reduceMotionOverride = true
  snap.keyframeWires[heroId] = Array(hugeIterWire.utf8)
  session.syncMotionApply([heroId])
  check(abs(hero.alpha - 0.25) < 0.01, "1e20 alternating iterations under Reduce Motion must land at 0.25, got \(hero.alpha)")

  snap.keyframeWires[heroId] = Array(fracIterWire.utf8)
  session.syncMotionApply([heroId])
  check(abs(hero.alpha - 0.5) < 0.01, "1.5 linear iterations under Reduce Motion must land at 0.5, got \(hero.alpha)")
  host.reduceMotionOverride = false

  snap.keyframeWires[heroId] = Array(zeroIterWire.utf8)
  session.syncMotionApply([heroId])
  check(hero.layer.animation(forKey: "exact.keyframe.0.opacity") == nil, "iterations == 0 must NOT attach CAKeyframeAnimation")
  check(abs(hero.alpha - 0.35) < 0.01, "iterations == 0 with fill forwards must commit 0.35, got \(hero.alpha)")

  snap.keyframeWires[heroId] = Array(negDelayActiveWire.utf8)
  session.syncMotionApply([heroId])
  let negAnim = hero.layer.animation(forKey: "exact.keyframe.0.opacity") as? CAKeyframeAnimation
  check(negAnim != nil, "partially elapsed negative delay must attach CAKeyframeAnimation")
  check(negAnim!.timeOffset == 0, "negative delay must NEVER use timeOffset, got \(negAnim!.timeOffset)")
  check(negAnim!.beginTime < hero.layer.convertTime(CACurrentMediaTime(), from: nil), "negative delay must set beginTime in the past")

  snap.keyframeWires[heroId] = Array(negDelayExpiredWire.utf8)
  session.syncMotionApply([heroId])
  check(hero.layer.animation(forKey: "exact.keyframe.0.opacity") == nil, "expired negative delay must skip CAKeyframeAnimation")
  check(abs(hero.alpha - 0.65) < 0.01, "expired negative delay with fill forwards must commit 0.65, got \(hero.alpha)")

  snap.transforms[heroId] = ExactSceneTransform(node: heroId, tx: 100, ty: 50, tx_pct: 0, ty_pct: 0, tz: 0)
  snap.keyframeWires[heroId] = Array(revEaseInWire.utf8)
  session.syncMotionApply([heroId])
  let revAnim = hero.layer.animation(forKey: "exact.keyframe.0.opacity") as? CAKeyframeAnimation
  check(revAnim != nil && revAnim!.timingFunctions?.count == 1, "reversed ease-in anim attached")
  let tf = revAnim!.timingFunctions![0]
  var cp1: [Float] = [0, 0]
  var cp2: [Float] = [0, 0]
  tf.getControlPoint(at: 1, values: &cp1)
  tf.getControlPoint(at: 2, values: &cp2)
  check(abs(cp1[0] - 0.0) < 0.01 && abs(cp1[1] - 0.0) < 0.01 && abs(cp2[0] - 0.58) < 0.01 && abs(cp2[1] - 1.0) < 0.01,
    "reversed ease-in must mirror control points to ease-out (0,0,0.58,1)")
  let revMidVal = 1.0 + MotionEasingSpec.easeIn.reversed().evaluate(at: 0.5) * (0.0 - 1.0)
  check(abs(revMidVal - 0.31536) < 0.002, "reversed ease-in midpoint must match Rust ~0.31536, got \(revMidVal)")
  let revTy = hero.layer.animation(forKey: "exact.keyframe.0.transform.translation.y") as? CAKeyframeAnimation
  let tyVals = (revTy?.values as? [CGFloat]) ?? []
  check(tyVals.count == 2 && abs(tyVals[0] - 0.0) < 0.01 && abs(tyVals[1] - 20.0) < 0.01,
    "explicit translate keyframes must replace restingTranslate")
  snap.transforms[heroId] = ExactSceneTransform(node: heroId, tx: 0, ty: 0, tx_pct: 0, ty_pct: 0, tz: 0, scale: 2, angle: 90)

  snap.keyframeWires[heroId] = Array(pausedWire.utf8)
  session.syncMotionApply([heroId])
  check(hero.layer.animation(forKey: "exact.keyframe.0.opacity") == nil, "paused animation attaches no running CAKeyframeAnimation")
  check(abs(hero.alpha - 0.5) < 0.01, "paused animation must render initial pose alpha=0.5, got \(hero.alpha)")
  check(abs(hero.layer.transform.m42 - 20.0) < 0.01, "paused animation must render initial pose ty=20, got \(hero.layer.transform.m42)")
  check(session.shadowTransforms[heroId] != nil && abs(session.shadowTransforms[heroId]!.m42 - 20.0) < 0.01, "paused pose syncs box shadow transform")

  check(abs(hero.layer.transform.m12 - 2.0) < 0.01, "paused translation preserves authored rotation and scale")
  snap.transforms.removeValue(forKey: heroId)
  snap.keyframeWires[heroId] = Array(spinWire.utf8)
  session.syncMotionApply([heroId])
  let scAnim = hero.layer.animation(forKey: "exact.keyframe.0.transform.scale") as? CAKeyframeAnimation
  check(scAnim != nil && scAnim!.repeatCount == .infinity && scAnim!.autoreverses, "infinite autoreversing scale attached")

  // --- 5. Ghost Exit Layer: zPosition/corners, departing skip, parent removal skip, off-window skip, 2048px cap ---
  let parentId: UInt32 = 29
  let parentView = UIView(frame: CGRect(x: 0, y: 220, width: 320, height: 200))
  parentView.tag = Int(parentId)
  session.addSubview(parentView)
  session.views[parentId] = parentView
  snap.nodes[parentId] = ExactSceneNode(node: parentId, generation: 1, width: 320, height: 200)

  let cardId: UInt32 = 30
  let card = UIView(frame: CGRect(x: 20, y: 20, width: 200, height: 60))
  card.layer.zPosition = 7
  card.layer.anchorPoint = CGPoint(x: 0.25, y: 0.75)
  card.layer.cornerRadius = 14
  card.layer.cornerCurve = .continuous
  card.layer.maskedCorners = [.layerMinXMinYCorner, .layerMaxXMinYCorner]
  card.alpha = 0.6
  card.backgroundColor = .systemBlue
  let content = UIView(frame: parentView.bounds)
  parentView.addSubview(content)
  let cardPaint = CALayer()
  parentView.layer.addSublayer(cardPaint)
  cardPaint.backgroundColor = card.layer.backgroundColor
  cardPaint.cornerCurve = card.layer.cornerCurve
  cardPaint.cornerRadius = card.layer.cornerRadius
  cardPaint.maskedCorners = card.layer.maskedCorners
  session.layers[cardId] = cardPaint
  parentView.addSubview(card)
  session.views[cardId] = card
  snap.nodes[cardId] = ExactSceneNode(node: cardId, generation: 1, width: 200, height: 60)
  snap.parents[cardId] = Int64(parentId)
  snap.keyframeAnims[cardId] = ExactSceneKeyframeAnim(node: cardId, flags: 2)
  snap.keyframeWires[cardId] = Array(exitBgWire.utf8)
  session.syncMotionApply([cardId])

  snap.nodes.removeValue(forKey: cardId)
  session.departingLayers.insert(parentView.layer)
  session.prepareExitMotion(cardId)
  check(host.activeGhostCount == 0, "departing ancestor must skip ghost creation")
  session.departingLayers.removeAll()
  snap.nodes[cardId] = ExactSceneNode(node: cardId, generation: 1, width: 200, height: 60)

  snap.nodes.removeValue(forKey: cardId)
  snap.keyframeAnims.removeValue(forKey: cardId)
  snap.keyframeWires.removeValue(forKey: cardId)
  session.prepareExitMotion(cardId)
  session.retireMotion(cardId)
  check(host.activeGhostCount == 1, "valid exit must spawn 1 ghost layer, got \(host.activeGhostCount)")
  let ghostLayer = parentView.layer.sublayers?.last
  check(ghostLayer != nil && ghostLayer !== card.layer, "ghost inserted above source layer")
  check(ghostLayer!.zPosition == 7, "ghost must copy zPosition=7")
  check(ghostLayer!.anchorPoint == CGPoint(x: 0.25, y: 0.75), "ghost must copy anchorPoint")
  check(ghostLayer!.cornerCurve == .continuous, "ghost must copy cornerCurve")
  check(ghostLayer!.maskedCorners == [.layerMinXMinYCorner, .layerMaxXMinYCorner], "ghost must copy maskedCorners")
  check(abs(ghostLayer!.opacity - 0.6) < 0.01, "ghost keeps live opacity 0.6")
  check(ghostLayer!.backgroundColor != nil, "exit with bg track sets ghost.backgroundColor")
  card.removeFromSuperview()
  session.views.removeValue(forKey: cardId)

  // Re-stacking the survivor after removal must leave its fading cover visible.
  cardPaint.removeFromSuperlayer()
  session.layers.removeValue(forKey: cardId)
  content.layer.zPosition = 7
  parentView.addSubview(content)
  let later = UIView(frame: parentView.bounds)
  later.layer.zPosition = 7
  parentView.addSubview(later)
  session.syncMotionApply([])
  check(parentView.layer.sublayers == [content.layer, ghostLayer!, later.layer],
    "the fading cover moved behind the surviving content or above a new overlay")
  check(ghostLayer!.animationKeys()?.isEmpty == false, "moving an exit layer stopped its animation")
  // Navigation lays out outlets again between scene revisions.
  parentView.bringSubviewToFront(content)
  parentView.bringSubviewToFront(later)
  host.restoreExitOrder()
  check(parentView.layer.sublayers == [content.layer, ghostLayer!, later.layer],
    "navigation layout must preserve exit order between revisions")

  // --- 6. Round-2 Regression: Recycle / Retire / Pool prunes attached activeGhosts (Neon P1) ---
  check(host.activeGhostCount == 1 && ghostLayer!.superlayer === parentView.layer, "ghost currently attached to parentView.layer")
  session.resetRecycledMotionView(parentId, parentView)
  check(host.activeGhostCount == 0, "resetRecycledMotionView on parent must strip attached activeGhosts, got \(host.activeGhostCount)")
  check(ghostLayer!.superlayer == nil, "pruned ghost must be removed from recycled parent superlayer")

  // Also test non-departing retire on parent strips attached ghosts:
  let retireParentId: UInt32 = 34
  let retireParent = UIView(frame: CGRect(x: 0, y: 220, width: 200, height: 100))
  retireParent.tag = Int(retireParentId)
  session.addSubview(retireParent)
  session.views[retireParentId] = retireParent
  snap.nodes[retireParentId] = ExactSceneNode(node: retireParentId, generation: 1, width: 200, height: 100)
  let retireChildId: UInt32 = 35
  let retireChild = UIView(frame: CGRect(x: 10, y: 10, width: 80, height: 40))
  retireChild.backgroundColor = .systemOrange
  retireParent.addSubview(retireChild)
  session.views[retireChildId] = retireChild
  snap.nodes[retireChildId] = ExactSceneNode(node: retireChildId, generation: 1, width: 80, height: 40)
  snap.parents[retireChildId] = Int64(retireParentId)
  snap.keyframeAnims[retireChildId] = ExactSceneKeyframeAnim(node: retireChildId, flags: 2)
  snap.keyframeWires[retireChildId] = Array(exitWire.utf8)
  session.syncMotionApply([retireChildId])
  snap.nodes.removeValue(forKey: retireChildId)
  session.prepareExitMotion(retireChildId)
  session.retireMotion(retireChildId)
  check(host.activeGhostCount == 1, "child exit spawns 1 ghost on retireParent")
  let retireGhost = retireParent.layer.sublayers?.last
  session.retireMotion(retireParentId)
  check(host.activeGhostCount == 0, "non-departing retireMotion on parent must strip attached activeGhosts")
  check(retireGhost?.superlayer == nil, "pruned ghost removed from retired parent")
  retireParent.removeFromSuperview()
  session.views.removeValue(forKey: retireParentId)

  // Also test resetPooledMotionLayer strips animations + ghosts on a pooled CALayer:
  let pooledLayer = CALayer()
  let dummyLayerAnim = CABasicAnimation(keyPath: "opacity")
  dummyLayerAnim.duration = 5.0
  pooledLayer.add(dummyLayerAnim, forKey: "stale.anim")
  session.resetPooledMotionLayer(pooledLayer)
  check(pooledLayer.animationKeys() == nil, "resetPooledMotionLayer must clear animations on pooled layer")

  // --- 7. Round-2 Regression: Exiting <image> captures non-blank pixels before retireImage (Neon P1) ---
  let imgId: UInt32 = 36
  let imgRenderer = UIGraphicsImageRenderer(size: CGSize(width: 40, height: 40))
  let redImg = imgRenderer.image {{ ctx in
    UIColor(red: 1, green: 0, blue: 0, alpha: 1).setFill()
    ctx.fill(CGRect(x: 0, y: 0, width: 40, height: 40))
  }}
  let imgView = UIImageView(frame: CGRect(x: 10, y: 10, width: 40, height: 40))
  imgView.image = redImg
  session.addSubview(imgView)
  session.views[imgId] = imgView
  snap.nodes[imgId] = ExactSceneNode(node: imgId, generation: 1, width: 40, height: 40)
  snap.keyframeAnims[imgId] = ExactSceneKeyframeAnim(node: imgId, flags: 2)
  snap.keyframeWires[imgId] = Array(exitWire.utf8)
  session.syncMotionApply([imgId])
  snap.nodes.removeValue(forKey: imgId)
  // Captures BEFORE imageView.image = nil (matching ApplierApply.remove order):
  session.prepareExitMotion(imgId)
  imgView.image = nil
  session.retireMotion(imgId)
  let imgGhost = session.layer.sublayers?.last
  check(imgGhost != nil && imgGhost !== imgView.layer, "image exit spawns ghost")
  let imgCG = imgGhost!.contents as! CGImage?
  check(imgCG != nil, "image exit ghost must capture non-nil CGImage")
  let px = centerPixelRGBA(imgCG!)
  check(px.0 > 200 && px.1 < 30 && px.2 < 30 && px.3 > 200, "image exit ghost must capture non-blank red pixels, got \(px)")
  imgView.removeFromSuperview()
  session.views.removeValue(forKey: imgId)
  session.resetRecycledMotionView(0, session)

  // Parent-removed, off-window, and 2048px giant ghost checks:
  let childId: UInt32 = 31
  let child = UIView(frame: CGRect(x: 0, y: 0, width: 100, height: 40))
  parentView.addSubview(child)
  session.views[childId] = child
  snap.nodes[childId] = ExactSceneNode(node: childId, generation: 1, width: 100, height: 40)
  snap.parents[childId] = Int64(parentId)
  snap.keyframeAnims[childId] = ExactSceneKeyframeAnim(node: childId, flags: 2)
  snap.keyframeWires[childId] = Array(exitWire.utf8)
  session.syncMotionApply([childId])
  snap.nodes.removeValue(forKey: parentId)
  snap.nodes.removeValue(forKey: childId)
  let ghostsBeforeParentSkip = host.activeGhostCount
  session.prepareExitMotion(childId)
  check(host.activeGhostCount == ghostsBeforeParentSkip, "removing node whose parent is also removed must skip ghost creation")
  session.retireMotion(childId)

  let offId: UInt32 = 32
  let offParent = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 100))
  let offView = UIView(frame: CGRect(x: 0, y: 0, width: 100, height: 40))
  offParent.addSubview(offView)
  session.views[offId] = offView
  snap.nodes[offId] = ExactSceneNode(node: offId, generation: 1, width: 100, height: 40)
  snap.keyframeAnims[offId] = ExactSceneKeyframeAnim(node: offId, flags: 2)
  snap.keyframeWires[offId] = Array(exitWire.utf8)
  session.syncMotionApply([offId])
  snap.nodes.removeValue(forKey: offId)
  let ghostsBeforeOffWindow = host.activeGhostCount
  session.prepareExitMotion(offId)
  check(host.activeGhostCount == ghostsBeforeOffWindow, "off-window view must skip ghost creation")
  session.retireMotion(offId)

  let giantId: UInt32 = 33
  let giant = UIView(frame: CGRect(x: 0, y: 0, width: 390, height: 10000))
  giant.backgroundColor = .systemGreen
  session.addSubview(giant)
  session.views[giantId] = giant
  snap.nodes[giantId] = ExactSceneNode(node: giantId, generation: 1, width: 390, height: 10000)
  snap.keyframeAnims[giantId] = ExactSceneKeyframeAnim(node: giantId, flags: 2)
  snap.keyframeWires[giantId] = Array(exitWire.utf8)
  session.syncMotionApply([giantId])
  snap.nodes.removeValue(forKey: giantId)
  session.prepareExitMotion(giantId)
  if let giantGhost = session.layer.sublayers?.last,
    let cg = giantGhost.contents as! CGImage?
  {{
    check(cg.width <= 2048 && cg.height <= 2048, "giant ghost bitmap must be capped <= 2048px, got \(cg.width)x\(cg.height)")
  }}
  session.retireMotion(giantId)

  // --- 8. Round-2 Regression 6A: Press-down after elapsed forwards anim has fromValue != toValue ---
  let reenterId: UInt32 = 40
  let reenterCtrl = UIControl(frame: CGRect(x: 20, y: 20, width: 160, height: 44))
  reenterCtrl.tag = Int(reenterId)
  session.addSubview(reenterCtrl)
  session.views[reenterId] = reenterCtrl
  snap.nodes[reenterId] = ExactSceneNode(node: reenterId, generation: 1, width: 160, height: 44)
  snap.keyframeAnims[reenterId] = ExactSceneKeyframeAnim(node: reenterId, flags: 1)
  snap.keyframeWires[reenterId] = Array(shortForwardsWire.utf8)
  snap.pressFeedback[reenterId] = ExactScenePressFeedback(
    node: reenterId, opacity: 0.5, scale: 1.0, bg_light: 0, bg_dark: 0, flags: MotionPressFlag.hasOpacity
  )
  session.syncMotionApply([reenterId])
  usleep(50_000) // Let 30ms forwards anim elapse without firing delegate -> applyPressVisual flushes it!
  triggerEvent(reenterCtrl, .touchDown)
  let pressOpAnim = reenterCtrl.layer.animation(forKey: "exact.press.opacity") as? CABasicAnimation
  check(pressOpAnim != nil, "press-down after elapsed forwards enter must attach CABasicAnimation")
  let fromOp = (pressOpAnim!.fromValue as? NSNumber)?.floatValue ?? -1
  let toOp = (pressOpAnim!.toValue as? NSNumber)?.floatValue ?? -1
  check(abs(fromOp - 0.8) < 0.02 && abs(toOp - 0.4) < 0.02 && abs(fromOp - toOp) > 0.3,
    "press-down after elapsed forwards anim must animate fromValue(0.8) != toValue(0.4), got from=\(fromOp) to=\(toOp)")

  // --- 9. Round-2 Regression 6B: Completed %-translate forwards anim does NOT replay on resize ---
  let pctId: UInt32 = 41
  let pctView = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 40))
  session.addSubview(pctView)
  session.views[pctId] = pctView
  snap.nodes[pctId] = ExactSceneNode(node: pctId, generation: 1, width: 200, height: 40)
  snap.keyframeAnims[pctId] = ExactSceneKeyframeAnim(node: pctId, flags: 1)
  snap.keyframeWires[pctId] = Array(pctTranslateWire.utf8)
  session.syncMotionApply([pctId])
  if let animObj = pctView.layer.animation(forKey: "exact.keyframe.0.transform.translation.x"),
    let delegate = animObj.delegate
  {{
    delegate.animationDidStop?(animObj, finished: true)
  }} else {{
    check(false, "%-translate forwards anim must attach completion delegate")
  }}
  check(pctView.layer.animation(forKey: "exact.keyframe.0.transform.translation.x") == nil, "completed %-translate anim removed")
  check(abs(pctView.layer.transform.m41 - 100.0) < 0.01, "completed 50% of 200px expected m41=100, got \(pctView.layer.transform.m41)")
  // Resize from 200 -> 400: MUST update committed pose to 200 WITHOUT re-attaching CAKeyframeAnimation!
  pctView.bounds.size = CGSize(width: 400, height: 40)
  snap.nodes[pctId] = ExactSceneNode(node: pctId, generation: 1, width: 400, height: 40)
  session.syncMotionApply([pctId])
  check(pctView.layer.animation(forKey: "exact.keyframe.0.transform.translation.x") == nil, "completed %-translate anim MUST NOT replay on resize")
  check(abs(pctView.layer.transform.m41 - 200.0) < 0.01, "resized 50% of 400px expected m41=200, got \(pctView.layer.transform.m41)")

  // --- 10. Round-2 Regression 7A: Declaration-order completion composition ---
  let declId: UInt32 = 42
  let declView = UIView(frame: CGRect(x: 0, y: 0, width: 100, height: 40))
  session.addSubview(declView)
  session.views[declId] = declView
  snap.nodes[declId] = ExactSceneNode(node: declId, generation: 1, width: 100, height: 40)
  snap.keyframeAnims[declId] = ExactSceneKeyframeAnim(node: declId, flags: 1)
  snap.keyframeWires[declId] = Array(declOrderWire.utf8)
  session.syncMotionApply([declId])
  let slowAnim = declView.layer.animation(forKey: "exact.keyframe.0.opacity")
  let fastAnim = declView.layer.animation(forKey: "exact.keyframe.1.opacity")
  check(slowAnim != nil && fastAnim != nil, "both declaration-order enter specs attached")
  // Complete spec 1 (fast -> 0.9) FIRST, then spec 0 (slow -> 0.4) SECOND:
  fastAnim!.delegate!.animationDidStop!(fastAnim!, finished: true)
  check(abs(declView.alpha - 0.9) < 0.01, "after fast spec 1 finishes, alpha=0.9")
  slowAnim!.delegate!.animationDidStop!(slowAnim!, finished: true)
  check(abs(declView.alpha - 0.9) < 0.01, "declaration order must keep later spec 1 (0.9) over slower spec 0 (0.4), got \(declView.alpha)")

  // --- 11. Round-2 Regression 7B: Premultiplied RGBA color interpolation ---
  let midColor = MotionHost.lerpPackedRGBA(0xffff_ffff, 0x0000_0000, 0.5)
  check(midColor == 0xffff_ff80, "premultiplied white->transparent at 0.5 must be 0xffffff80, got 0x\(String(midColor, radix: 16))")
  let bgId: UInt32 = 43
  let bgView = UIView(frame: CGRect(x: 0, y: 0, width: 80, height: 40))
  session.addSubview(bgView)
  session.views[bgId] = bgView
  snap.nodes[bgId] = ExactSceneNode(node: bgId, generation: 1, width: 80, height: 40)
  snap.keyframeAnims[bgId] = ExactSceneKeyframeAnim(node: bgId, flags: 1)
  snap.keyframeWires[bgId] = Array(premulBgWire.utf8)
  host.reduceMotionOverride = true
  session.syncMotionApply([bgId])
  host.reduceMotionOverride = false
  let comps = bgView.layer.backgroundColor?.components ?? []
  check(comps.count == 4 && comps[0] > 0.99 && comps[1] > 0.99 && comps[2] > 0.99 && abs(comps[3] - 128.0 / 255.0) < 0.01,
    "premultiplied Reduce Motion white->transparent midpoint must keep RGB=1.0 and alpha~0.502, got \(comps)")

  // --- 12. Round-2 Regression 7C: Zero-duration / zero-iteration with positive delay ---
  let zdId: UInt32 = 44
  let zdView = UIView(frame: CGRect(x: 0, y: 0, width: 80, height: 40))
  session.addSubview(zdView)
  session.views[zdId] = zdView
  snap.nodes[zdId] = ExactSceneNode(node: zdId, generation: 1, width: 80, height: 40)
  snap.keyframeAnims[zdId] = ExactSceneKeyframeAnim(node: zdId, flags: 1)

  // 12a. duration=0, delay=120ms, fill=both -> holds before-phase 0.2 at t=0, commits 0.8 after delay!
  snap.keyframeWires[zdId] = Array(zeroDurDelayBothWire.utf8)
  session.syncMotionApply([zdId])
  let zdBothAnim = zdView.layer.animation(forKey: "exact.keyframe.0.delay") as? CAKeyframeAnimation
  check(zdBothAnim != nil && zdBothAnim!.beginTime > zdView.layer.convertTime(CACurrentMediaTime(), from: nil),
    "zero-duration + positive delay must schedule delayed CA completion")
  check(abs(zdView.alpha - 0.2) < 0.01, "zero-duration + positive delay with fill=both must hold before-phase 0.2 at t=0, got \(zdView.alpha)")
  zdBothAnim!.delegate!.animationDidStop!(zdBothAnim!, finished: true)
  check(abs(zdView.alpha - 0.8) < 0.01, "zero-duration + positive delay with fill=both must commit 0.8 after delay, got \(zdView.alpha)")
  check(zdView.layer.animation(forKey: "exact.keyframe.0.delay") == nil, "delay animation removed on completion")

  // 12b. duration=0, delay=120ms, fill=forwards -> stays resting 1.0 at t=0, commits 0.8 after delay!
  zdView.alpha = 1.0
  snap.keyframeWires[zdId] = Array(zeroDurDelayFwdWire.utf8)
  session.syncMotionApply([zdId])
  let zdFwdAnim = zdView.layer.animation(forKey: "exact.keyframe.0.delay") as? CAKeyframeAnimation
  check(zdFwdAnim != nil, "zero-duration + positive delay forwards must schedule delayed completion")
  check(abs(zdView.alpha - 1.0) < 0.01, "zero-duration + positive delay forwards must NOT commit 0.8 at t=0, got \(zdView.alpha)")
  zdFwdAnim!.delegate!.animationDidStop!(zdFwdAnim!, finished: true)
  check(abs(zdView.alpha - 0.8) < 0.01, "zero-duration + positive delay forwards commits 0.8 after delay, got \(zdView.alpha)")

  // 12c. iterations=0, delay=120ms, fill=forwards -> stays resting 1.0 at t=0, commits 0.35 after delay!
  zdView.alpha = 1.0
  snap.keyframeWires[zdId] = Array(zeroIterDelayFwdWire.utf8)
  session.syncMotionApply([zdId])
  let ziFwdAnim = zdView.layer.animation(forKey: "exact.keyframe.0.delay") as? CAKeyframeAnimation
  check(ziFwdAnim != nil, "zero-iteration + positive delay forwards must schedule delayed completion")
  check(abs(zdView.alpha - 1.0) < 0.01, "zero-iteration + positive delay forwards must NOT commit 0.35 at t=0, got \(zdView.alpha)")
  ziFwdAnim!.delegate!.animationDidStop!(ziFwdAnim!, finished: true)
  check(abs(zdView.alpha - 0.35) < 0.01, "zero-iteration + positive delay forwards commits 0.35 after delay, got \(zdView.alpha)")

  // 12d. duration=0, delay=120ms, fill=backwards -> holds 0.2 at t=0, restores resting 1.0 after delay!
  zdView.alpha = 1.0
  snap.keyframeWires[zdId] = Array(zeroDurDelayBackWire.utf8)
  session.syncMotionApply([zdId])
  let zdBackAnim = zdView.layer.animation(forKey: "exact.keyframe.0.delay") as? CAKeyframeAnimation
  check(zdBackAnim != nil, "zero-duration + positive delay backwards must schedule delayed completion")
  check(abs(zdView.alpha - 0.2) < 0.01, "zero-duration + positive delay backwards holds 0.2 at t=0, got \(zdView.alpha)")
  zdBackAnim!.delegate!.animationDidStop!(zdBackAnim!, finished: true)
  check(abs(zdView.alpha - 1.0) < 0.01, "zero-duration + positive delay backwards restores resting 1.0 after delay, got \(zdView.alpha)")

  // --- 13. Round-2 Regression 7D: Paused toggle preserves elapsed progress and resumes from it ---
  let ptId: UInt32 = 45
  let ptView = UIView(frame: CGRect(x: 0, y: 0, width: 80, height: 40))
  session.addSubview(ptView)
  session.views[ptId] = ptView
  snap.nodes[ptId] = ExactSceneNode(node: ptId, generation: 1, width: 80, height: 40)
  snap.keyframeAnims[ptId] = ExactSceneKeyframeAnim(node: ptId, flags: 1)
  snap.keyframeWires[ptId] = Array(pauseToggleRunningWire.utf8)
  session.syncMotionApply([ptId])
  check(ptView.layer.animation(forKey: "exact.keyframe.0.opacity") != nil, "running anim attached before pause")
  usleep(120_000) // ~120ms of 400ms -> ~0.30 progress
  snap.keyframeWires[ptId] = Array(pauseTogglePausedWire.utf8)
  session.syncMotionApply([ptId])
  check(ptView.layer.animation(forKey: "exact.keyframe.0.opacity") == nil, "paused toggle removes running CA animation")
  let pausedAlpha1 = ptView.alpha
  check(pausedAlpha1 > 0.15 && pausedAlpha1 < 0.85, "pausing mid-flight must hold elapsed progress (not jump back to 0), got \(pausedAlpha1)")
  usleep(60_000)
  check(abs(ptView.alpha - pausedAlpha1) < 0.001, "paused progress must remain frozen while paused")
  // Unpause -> must resume from elapsed progress (beginTime in the past, NOT t=0)!
  snap.keyframeWires[ptId] = Array(pauseToggleRunningWire.utf8)
  session.syncMotionApply([ptId])
  let resumedAnim = ptView.layer.animation(forKey: "exact.keyframe.0.opacity") as? CAKeyframeAnimation
  let layerNow = ptView.layer.convertTime(CACurrentMediaTime(), from: nil)
  check(resumedAnim != nil && resumedAnim!.beginTime > 0 && resumedAnim!.beginTime < layerNow,
    "unpausing must resume from elapsed offset (beginTime < now), got beginTime=\(resumedAnim?.beginTime ?? 0) now=\(layerNow)")
  usleep(80_000)
  snap.keyframeWires[ptId] = Array(pauseTogglePausedWire.utf8)
  session.syncMotionApply([ptId])
  let pausedAlpha2 = ptView.alpha
  check(pausedAlpha2 > pausedAlpha1 + 0.08, "second pause after resume must advance monotonically: \(pausedAlpha1) -> \(pausedAlpha2)")
{round3_checks}
  checkExitSnapshots(session, snap, exitWire, exitBgWire)

  // Clean detach releases host and removes all active ghosts.
  session.detachMotionHost()
  check(MotionHost.attached(to: session) == nil, "detachMotionHost must release MotionHost")

  print("MOTION_PROBE_OK")
}}

MainActor.assumeIsolated {{ runProbe() }}
"#
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let main_swift = tmp.path().join("main.swift");
    let wire_swift = tmp.path().join("MotionWire.swift");
    let bin = tmp.path().join("motion_probe");
    fs::write(&main_swift, harness).expect("write main.swift");
    fs::write(&wire_swift, exact_scene::MOTION_SWIFT).expect("write MotionWire.swift");

    let motion_host = repo_root().join("apple/motion/MotionHost.swift");
    let shadow_exit = repo_root().join("apple/motion/ShadowExit.swift");
    let motion_keyframes = repo_root().join("apple/motion/MotionKeyframes.swift");
    let sdk = sim_sdk();
    let target = sim_target();

    let compile = Command::new("xcrun")
        .args([
            "--sdk",
            "iphonesimulator",
            "swiftc",
            "-target",
            &target,
            "-sdk",
            &sdk,
            "-D",
            "APPEARANCE",
            "-D",
            "NAVIGATION",
            "-D",
            "BACK_GUARDS",
            "-framework",
            "UIKit",
            "-framework",
            "QuartzCore",
            "-o",
            bin.to_str().unwrap(),
            main_swift.to_str().unwrap(),
            wire_swift.to_str().unwrap(),
            repo_root()
                .join("apple/motion/KeyframeTracks.swift")
                .to_str()
                .unwrap(),
            motion_host.to_str().unwrap(),
            shadow_exit.to_str().unwrap(),
            motion_keyframes.to_str().unwrap(),
        ])
        .output()
        .expect("run swiftc");
    assert!(
        compile.status.success(),
        "swiftc failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );

    let owned_sim;
    let udid = if let Ok(explicit) = std::env::var("EXACT_MOTION_SIM_UDID") {
        explicit
    } else {
        owned_sim = Simulator::fresh_named(&format!("motion-probe-{}", std::process::id()))
            .expect("owned iOS simulator");
        owned_sim.id.clone()
    };
    let run = Command::new("xcrun")
        .args(["simctl", "spawn", &udid, bin.to_str().unwrap()])
        .output()
        .expect("xcrun simctl spawn");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success() && stdout.contains("MOTION_PROBE_OK"),
        "simulator motion probe failed (status={:?}):\nstdout: {stdout}\nstderr: {stderr}",
        run.status
    );
}
