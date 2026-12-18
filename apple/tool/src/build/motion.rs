//! Opt-in UIKit tactile press feedback + CSS keyframe animation host wiring (`P9`).

use std::fs;
use std::path::{Path, PathBuf};

use super::swift_hooks::SwiftHooks;

pub(super) const MOTION_HOOKS: &str =
    "@MainActor @inline(__always) func syncMotionApplyHook(_ view: SessionView, _ touched: Set<UInt32>) { view.syncMotionApply(touched) }\n\
     @MainActor @inline(__always) func restoreExitOrderHook(_ view: SessionView) { MotionHost.attached(to: view)?.restoreExitOrder() }\n\
     @MainActor @inline(__always) func reapplyMotionTransformsHook(_ view: SessionView, _ revision: SceneRevision) { view.reapplyMotionTransforms(revision) }\n\
     @MainActor @inline(__always) func prepareExitMotionHook(_ view: SessionView, _ id: UInt32) { view.prepareExitMotion(id) }\n\
     @MainActor @inline(__always) func retireMotionHook(_ view: SessionView, _ id: UInt32) { view.retireMotion(id) }\n\
     @MainActor @inline(__always) func resetRecycledMotion(_ view: SessionView, _ id: UInt32, _ child: UIView) { view.resetRecycledMotionView(id, child) }\n\
     @MainActor @inline(__always) func resetPooledLayerMotion(_ view: SessionView, _ layer: CALayer) { view.resetPooledMotionLayer(layer) }\n\
     @MainActor @inline(__always) func refreshMotionAppearanceHook(_ view: SessionView) { view.refreshMotionAppearance() }\n\
     @MainActor @inline(__always) func closeMotionHost(_ view: SessionView) { view.detachMotionHost() }\n";

pub(super) fn presents_transforms(hooks: &SwiftHooks) -> bool {
    hooks.gestures || hooks.transform || hooks.motion
}

pub(super) fn emit_effect_hooks(out: &mut String, hooks: &SwiftHooks) {
    if hooks.appearance && presents_transforms(hooks) {
        out.push_str(
            "@inline(__always) func presentsTransforms(_: SessionView) -> Bool { true }\n",
        );
    }
    if hooks.scroll_edge {
        out.push_str(super::swift_hooks::window_hooks::SCROLL_EDGE_HOOKS);
        if hooks.appearance {
            out.push_str(
                r#"@MainActor func restoreBarEdge(_ nav: UINavigationController) {
  guard #available(iOS 26.0, *), let page = nav.topViewController,
    let scroll = page.contentScrollView(for: .top) as? SceneScroll,
    scroll.topEdgeEffect.style == .soft else { return }
  DispatchQueue.main.async { [weak page, weak scroll] in
    guard let page, let scroll, scroll.window != nil, let nav = page.navigationController,
      nav.topViewController === page, !nav.isNavigationBarHidden,
      page.contentScrollView(for: .top) === scroll, scroll.topEdgeEffect.style == .soft,
      !scroll.topEdgeEffect.isHidden else { return }
    scroll.lowerBarContent()
  }
}
"#,
            );
        }
    }
    if hooks.refresh {
        out.push_str(super::swift_link::REFRESH_HOOKS);
    }
    if hooks.motion {
        out.push_str(MOTION_HOOKS);
    }
    if hooks.box_shadow {
        out.push_str("@MainActor @inline(__always) func outerShadowLayers(_ view: SessionView, _ id: UInt32) -> [CALayer] { BoxShadowHost.attached(to: view)?.outerLayers(for: id) ?? [] }\n");
    }
    match (hooks.motion, hooks.gestures) {
        (true, true) => out.push_str(include_str!("../../../motion/GestureMotion.swift")),
        (true, false) => out.push_str(
            "@inline(__always) func gestureMotionTarget(_: SessionView, _: UInt32) -> MotionRestTransform? { nil }\n\
             @inline(__always) func gestureMotionPose(_: SessionView, _: UInt32) -> (transform: MotionRestTransform, alpha: CGFloat)? { nil }\n",
        ),
        (false, true) => out.push_str(
            "@inline(__always) func gestureMotionVisual(_: SessionView?, _: UInt64, _: ExactGestureBridge.Sample) -> (CATransform3D, CGFloat)? { nil }\n",
        ),
        (false, false) => {}
    }
}

pub(super) fn select(
    plan: &exact_plan::Plan,
    canvas: bool,
    resident: bool,
    dynamic_core: bool,
    sources: &mut Vec<PathBuf>,
) -> crate::Result<bool> {
    let uses_motion = exact_core_link::plan_uses_press_feedback(plan)
        || exact_core_link::plan_uses_animations(plan);
    if canvas && uses_motion {
        return Err("UIKit motion is unavailable for Canvas plans".into());
    }
    let motion = !canvas && (resident || dynamic_core || uses_motion);
    if motion {
        sources.push(crate::root().join("apple/motion/KeyframeTracks.swift"));
        sources.push(crate::root().join("apple/motion/MotionHost.swift"));
        sources.push(crate::root().join("apple/motion/MotionKeyframes.swift"));
    }
    Ok(motion)
}

pub(super) fn emit_wire_sources(
    out: &Path,
    tier2: bool,
    box_shadow: bool,
    motion: bool,
    sources: &mut Vec<PathBuf>,
) -> crate::Result<()> {
    if tier2 {
        fs::write(out.join("ExglWire.swift"), exact_scene::EXGL_SWIFT)
            .map_err(|e| e.to_string())?;
        sources.push(out.join("ExglWire.swift"));
    }
    if box_shadow {
        fs::write(out.join("ShadowWire.swift"), exact_scene::SHADOW_SWIFT)
            .map_err(|e| e.to_string())?;
        sources.push(out.join("ShadowWire.swift"));
    }
    if motion {
        fs::write(out.join("MotionWire.swift"), exact_scene::MOTION_SWIFT)
            .map_err(|e| e.to_string())?;
        sources.push(out.join("MotionWire.swift"));
    }
    Ok(())
}
