//! Opt-in macOS link emitters for native form controls (`Select`/`Checkbox`/`Switch`/`Range`),
//! multi-layer `BoxShadow`, `Shortcut`s, `ContextMenu`s, `ExactApp` multi-window, ordered
//! `HostCommand`s and text selection (`LLP 1258.001` D1-D3, `LLP 1258.003` D2, `P9`).

use crate::build::SelectedPlan;

pub(crate) const PICKER_VALUE: &str = include_str!("../../../apple/scene/PickerValue.swift");

pub(crate) fn emit_selection(selected: &SelectedPlan, swift: &mut String) {
    if selected.field_selection || selected.document_selection {
        swift.push_str(include_str!("../swift/SelectionEvents.swift"));
        swift.push_str(&format!(
            "let macMeasuresRanges = {}\n",
            selected.range_frame
        ));
    } else {
        swift.push_str("struct MacSelections {}\n@inline(__always) func refreshAppSelection(_ host: SessionView) {}\n");
    }
    swift.push_str(if selected.field_selection {
        include_str!("../swift/SelectionCommands.swift")
    } else {
        "struct MacFieldSelection {\n  @inline(__always) func focus(_ host: SessionView?, _ id: UInt32, _ field: NSView, _ editor: NSTextView?) {}\n  @inline(__always) func reset() {}\n  @inline(__always) func refresh() {}\n}\nstruct MacFieldCommandStub {\n  @inline(__always) func consume(_ host: SessionView, _ kind: UInt32, _ arg: UInt32, _ edits: MacTextReplacement) -> Bool { false }\n}\ntypealias MacFieldCommand = MacFieldCommandStub\n"
    });
    swift.push_str(if selected.document_selection {
        r#"typealias MacDocumentSelection = MacSelectionWatch
@MainActor func clearMacDocumentSelection(_ host: SessionView) {
  for case let view as SceneTextView in host.views.values {
    guard let reader = MacParagraph.reader(view), reader.selectedRange().length > 0,
      reader.window === macInputWindow(host) else { continue }
    reader.setSelectedRange(NSRange(location: 0, length: 0))
  }
}
"#
    } else {
        "struct MacDocumentSelection {\n  @inline(__always) func bind(_ host: SessionView, _ id: UInt32, _ view: NSView, _ editor: NSTextView, paragraph: Bool) {}\n}\n@inline(__always) func clearMacDocumentSelection(_ host: SessionView) {}\n"
    });
}

pub(crate) fn emit_route_owners(selected: &SelectedPlan, header: &mut String, swift: &mut String) {
    swift.push_str(if selected.native_chain {
        include_str!("../swift/SheetChain.swift")
    } else {
        include_str!("../swift/PlainSheet.swift")
    });
    swift.push_str(include_str!("../swift/RouteOwners.swift"));
    swift.push_str(include_str!("../swift/RoutePlacement.swift"));
    if selected.route_inspectors && selected.captured.is_some() {
        let prefix = selected.session_prefix();
        header.push_str(&format!(
            "ExactColumnRect {prefix}inspector_column(void *);\n"
        ));
        swift.push_str(&format!(
            "private let macInspectorColumn = {prefix}inspector_column\n"
        ));
    }
    if selected.worker_engine && selected.route_inspectors {
        header.push_str("bool exact_worker_owners_released(void *);\n");
        swift.push_str("private let macOwnersReleased = exact_worker_owners_released\n");
        header.push_str(
            "int32_t exact_worker_attach_inspector(void *, uint64_t, ExactContentOwnerId, bool);\n",
        );
        swift.push_str("let exact_session_attach_inspector = exact_worker_attach_inspector\n");
    } else {
        swift.push_str(
            "private func macOwnersReleased(_ session: UnsafeMutableRawPointer) -> Bool { true }\n",
        );
    }
    if selected.route_inspectors && !selected.scroll {
        swift.push_str("@MainActor func saveMacInspectorReader(_ host: SessionView, _ id: ExactContentOwnerId) {}\n");
    }
    swift.push_str(if selected.route_inspectors {
        include_str!("../swift/Inspector.swift")
    } else {
        include_str!("../swift/NoInspector.swift")
    });
}

pub(crate) fn emit_desktop_links(selected: &SelectedPlan, header: &mut String, swift: &mut String) {
    if selected.scroll {
        swift.push_str(if selected.route_inspectors {
            include_str!("../swift/InspectorReader.swift")
        } else {
            include_str!("../swift/NoInspectorReader.swift")
        });
    }
    let prefix = selected.session_prefix();
    if selected.archive_plan.wakelock {
        exact_apple_tool::build::wakelock::register(prefix, header, swift);
        swift.push_str(include_str!("../../../apple/wakelock/WakeCombiner.swift"));
        swift.push_str(include_str!("../swift/Wakelock.swift"));
    } else {
        swift.push_str("@inline(__always) func syncMacWakelock(_: SessionView) {}\n@inline(__always) func closeMacWakelock(_: SessionView) {}\n");
    }
    if selected.archive_plan.clipboard_writer {
        exact_apple_tool::build::clipboard::register(prefix, header, swift);
    } else {
        swift.push_str("@inline(__always) func drainClipboardWrites(_: SessionView) {}\n@inline(__always) func closeClipboardWriter(_: SessionView) {}\n");
    }
    swift.push_str(if selected.mouse_press {
        "let macMouseActivation: UInt32? = SceneNativeEvent.activate.rawValue\n"
    } else {
        "let macMouseActivation: UInt32? = nil\n"
    });
    emit_window_page(selected, header, swift);
    emit_video_and_world_links(selected, swift);
    emit_form_control_links(selected, swift);
    emit_box_shadow_links(selected, swift);
    if selected.inline_paragraphs || selected.origin {
        swift.push_str(include_str!("../swift/InlineRuns.swift"));
        if selected.archive_plan.mac_markdown {
            swift.push_str(include_str!("../swift/MarkdownRuns.swift"));
        } else {
            swift.push_str("@inline(__always) func macMarkdownRuns(_: SessionView, _: Snapshot, _: UInt32, _: String, _: inout MacUpdateFonts) -> [MacMarkdownSpan] { [] }\n");
        }
    } else {
        swift.push_str(r#"
struct MacInlineRuns: Hashable {
  static let enabled = false
  var joined: String? { nil }
  init() {}
  init(_ host: SessionView, _ snapshot: Snapshot, _ id: UInt32, _ text: String, _ fonts: inout MacUpdateFonts) {}
  func attributed(_ style: NSParagraphStyle, _ fallback: Any, _ dark: Bool) -> NSAttributedString? { nil }
}
"#);
    }
    swift.push_str(if selected.hrefs && (selected.inline_paragraphs || selected.origin) {
        include_str!("../swift/InlineLinks.swift")
    } else {
        r#"struct MacInlineHits {
  @inline(__always) func link(in view: SceneTextView, at point: NSPoint) -> SceneLinkTextView? { nil }
}
"#
    });
    if selected.text_selection && selected.native_hints {
        swift.push_str(include_str!("../swift/SelectableParagraph.swift"));
    } else {
        swift.push_str(r#"
@MainActor enum MacParagraph {
  @inline(__always) static func display(_ reader:NSTextView, _ text:NSAttributedString) {}
  @inline(__always) static func reader(_ view: SceneTextView) -> NSTextView? { nil }
  @inline(__always) static func configure(_ host: SessionView, _ view: SceneTextView, _ snapshot: Snapshot, _ id: UInt32, _ enabled: Bool, _ pointerNone: Bool) {}
}
"#);
    }
    if selected.gradient && selected.native_hints {
        swift.push_str(include_str!("../../../apple/gradient/NativeGradient.swift"));
    } else {
        swift.push_str(
            r#"
struct NativeGradient {
  @inline(__always) static func current(_ view: AnyObject) -> NativeGradient? { nil }
  @inline(__always) static func clear(_ view: AnyObject) {}
  @inline(__always) static func configure(_ view: AnyObject, _ snapshot: Snapshot, _ id: UInt32) {}
  @inline(__always) func paint(_ owner: CALayer, dark: Bool) {}
}
"#,
        );
    }
    if selected.share {
        swift.push_str(include_str!("../../../apple/swift/ShareRequest.swift"));
        swift.push_str(include_str!("../swift/Share.swift"));
    } else {
        swift.push_str(
            r#"
struct MacShare {
  @inline(__always) func apply(_: SessionView, _: UInt32, _: UInt32) {}
}
"#,
        );
    }
    if selected.fades {
        swift.push_str(exact_scene::MOTION_SWIFT);
        swift.push_str(include_str!("../../../apple/motion/KeyframeTracks.swift"));
        swift.push_str(include_str!("../swift/Fades.swift"));
    } else {
        swift.push_str(
            r#"
struct MacFades {
  @inline(__always) func retire(_ host: SessionView, _ snapshot: Snapshot, _ removed: [UInt32], _ whole: Bool, _ recycled: (UInt32) -> Bool) {}
  @inline(__always) func apply(_ host: SessionView, _ snapshot: Snapshot, _ updates: [UInt32]) {}
}
"#,
        );
    }
    if selected.transform {
        swift.push_str(include_str!("../swift/Transform.swift"));
    } else {
        swift.push_str(
            r#"
extension Revision { var macTransformNodes: EmptyCollection<UInt32> { .init() } }
@MainActor @inline(__always) func restoreMacScaleVisibility(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision) {}
@inline(__always) func macRouteCollapsed(_ snapshot: Snapshot, _ id: UInt32) -> Bool { false }
@MainActor @inline(__always) func placeMacView(_ view: NSView, _ frame: CGRect, _ id: UInt32, _ snapshot: Snapshot) -> Bool {
  guard view.frame != frame else { return false }
  view.frame = frame
  return true
}
"#,
        );
    }
    if selected.layout_transitions && selected.worker_engine {
        header.push_str("bool exact_worker_frame_resized(void *);\n");
        swift.push_str(
            r#"
@MainActor struct MacLayoutViewport {
  static let enabled = true
  func changed(_ host: SessionView) -> Bool {
    host.placementScale != host.textScale || (host.session.map(exact_worker_frame_resized) ?? false)
  }
}
"#,
        );
    } else if selected.layout_transitions {
        swift.push_str(include_str!("../swift/LayoutViewport.swift"));
    } else {
        swift.push_str(
            r#"
struct MacLayoutViewport {
  static let enabled = false
  @inline(__always) func changed(_ host: SessionView) -> Bool { false }
}
"#,
        );
    }
    if selected.transitions {
        swift.push_str(include_str!(
            "../../../apple/transform/TransitionTiming.swift"
        ));
        swift.push_str(include_str!("../swift/Transitions.swift"));
    } else {
        swift.push_str(
            r#"
struct MacBackground {
  @inline(__always) mutating func configure(_ snapshot: Snapshot, _ node: ExactSceneNode) {}
  @inline(__always) mutating func reset() {}
  @inline(__always) func detach() {}
  var active: Bool { false }
  @inline(__always) func painted(_ layer: CALayer) {}
}
struct MacTransitions {
  @inline(__always) init(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision) {}
  @inline(__always) mutating func placing(_ host: SessionView, _ snapshot: Snapshot, _ id: UInt32) {}
  @inline(__always) func apply(_ host: SessionView, _ snapshot: Snapshot) {}
  @inline(__always) static func reset(_ view: NSView) {}
  @inline(__always) static func settleScale(_ view: NSView) {}
}
"#,
        );
    }
    emit_shortcut_and_context_menu_links(selected, swift);
    emit_multi_window_and_host_command_links(selected, header, swift);
}

fn emit_window_page(selected: &SelectedPlan, header: &mut String, swift: &mut String) {
    if !selected.window_page {
        swift.push_str("@inline(__always) func publishWindowPage(_ host: SessionView) {}\n");
        return;
    }
    let entry = if selected.worker_engine {
        "exact_worker_window_page"
    } else {
        "exact_mac_window_page"
    };
    header.push_str(&format!("int32_t {entry}(void *, bool, bool, uint16_t);\n"));
    swift.push_str(&format!(
        r#"
@MainActor private func macWindowPage(_ host: SessionView) -> (focused: Bool, kept: Bool, restores: UInt16) {{
  guard host.isPrimaryWindow, let app = NSApp.delegate as? ExactMacAppDelegate
  else {{ return (host.isWindowKey, false, 0) }}
  let kept = app.keptWindow.active
  return (host.isWindowKey && !kept, kept, app.keptWindow.restores)
}}

@MainActor func publishWindowPage(_ host: SessionView) {{
  guard !host.retired, let raw = host.session else {{ return }}
  let page = macWindowPage(host)
  let status = {entry}(raw, page.focused, page.kept, page.restores)
  if status < 0 {{
    // Retry only the current sample. A later restore supersedes an earlier hide.
    DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(8)) {{ [weak host] in
      guard let host, macWindowPage(host) == page else {{ return }}
      publishWindowPage(host)
    }}
  }} else if status == 0 {{
    host.presentRefusal(host.sessionError())
  }} else if !macCoreOffMain {{
    // A key change can arrive inside take() while installing a child window.
    DispatchQueue.main.async {{ [weak host] in host?.take() }}
  }}
}}
"#
    ));
}

fn emit_video_and_world_links(selected: &SelectedPlan, swift: &mut String) {
    if selected.video {
        swift.push_str(
            r#"@inline(__always) func isVideoSceneKind(_ kind: UInt32) -> Bool { kind == SceneKind.video.rawValue }
func makeMacVideoView(_ id: UInt32) -> NSView { SceneVideoView(nodeId: id, frame: .zero) }
func isMacVideoView(_ view: NSView) -> Bool { view is SceneVideoView }
func retireMacVideo(_ view: NSView) {
  (view as? SceneVideoView)?.stopPlayback()
}
func closeMacVideos(_ host: SessionView) {
  for case let view as SceneVideoView in host.views.values { view.stopPlayback() }
}
func resetRecycledMacVideo(_ view: NSView, newId: UInt32) {
  (view as? SceneVideoView)?.resetForRecycle(newId: newId)
}
func configureMacVideoView(_ view: NSView, _ id: UInt32, _ snapshot: Snapshot, _ testId: String?) -> Bool {
  guard let vid = view as? SceneVideoView else { return false }
  let row: ExactSceneVideoMedia? = snapshot.row(id, .videomedia)
  let src = row == nil ? "" : stringBytes {
    exact_snapshot_side_text(snapshot.raw, SceneTable.videomedia.rawValue, UInt64(id), $0)
  }
  let paint: ExactScenePaint? = snapshot.row(id, .paint)
  vid.axHidden = snapshot.isAccessibilityHidden(id)
  vid.configure(
    source: src, flags: row?.flags ?? 1, fit: row?.fit ?? 0, label: snapshot.name(id), paint: paint)
  vid.setAccessibilityIdentifier(testId ?? "")
  return true
}
func prepareMacVideoSnapshot(_ view: NSView) {
  (view as? SceneVideoView)?.prepareForSnapshot()
}
"#,
        );
    } else {
        swift.push_str(
            r#"@inline(__always) func isVideoSceneKind(_ kind: UInt32) -> Bool { false }
@inline(__always) func makeMacVideoView(_ id: UInt32) -> NSView { SceneBoxView(nodeId: id, frame: .zero) }
@inline(__always) func isMacVideoView(_ view: NSView) -> Bool { false }
@inline(__always) func retireMacVideo(_ view: NSView) {}
@inline(__always) func closeMacVideos(_ host: SessionView) {}
@inline(__always) func resetRecycledMacVideo(_ view: NSView, newId: UInt32) {}
@inline(__always) func configureMacVideoView(_ view: NSView, _ id: UInt32, _ snapshot: Snapshot, _ testId: String?) -> Bool { false }
@inline(__always) func prepareMacVideoSnapshot(_ view: NSView) {}
"#,
        );
    }

    if selected.worlds {
        swift.push_str(&selected.world_selector);
        swift.push_str(
            r#"@inline(__always) func isWorldSceneKind(_ kind: UInt32) -> Bool { kind == SceneKind.canvas.rawValue }
@MainActor func makeMacWorldView() -> NSView { MacWorldView(frame: .zero) }
@MainActor func isMacWorldView(_ view: NSView) -> Bool { view is MacWorldView }
@MainActor func configureMacWorldView(_ view: NSView, _ id: UInt32, _ snapshot: Snapshot, _ host: SessionView, _ testId: String?) -> Bool {
  guard let wv = view as? MacWorldView else { return false }
  if wv.onRecord == nil {
    guard let surface = worldSurface(snapshot.row(id, .site)) else {
      NSLog("Exact world refusal: missing canvas surface for node %u", id)
      return true
    }
    wv.surfaceName = surface
    wv.onRecord = { [weak host] json in
      guard let host, let s = host.session else { return }
      let nb = Array(surface.utf8)
      let jb = Array(json.utf8)
      let ok = nb.withUnsafeBufferPointer { np in
        jb.withUnsafeBufferPointer { jp in
          exact_session_set_surface_record(s, np.baseAddress, np.count, jp.baseAddress, jp.count)
        }
      }
      if ok { host.take() }
    }
    wv.onRefusal = { msg in fputs("exact-macos world refusal: \(msg)\n", stderr) }
  }
  if wv.window != nil { wv.mountIfNeeded() }
  if let testId { wv.setAccessibilityIdentifier(testId) }
  return true
}
@MainActor func drainMacWorldCommands(_ host: SessionView) {
  guard let s = host.session else { return }
  while true {
    var tPtr: UnsafePointer<UInt8>?
    var mPtr: UnsafePointer<UInt8>?
    var tLen = 0
    var mLen = 0
    if !exact_session_take_surface_message(s, &tPtr, &tLen, &mPtr, &mLen) { break }
    let target = tPtr.map { String(decoding: UnsafeBufferPointer(start: $0, count: tLen), as: UTF8.self) } ?? "world"
    let msg = mPtr.map { String(decoding: UnsafeBufferPointer(start: $0, count: mLen), as: UTF8.self) } ?? ""
    for v in host.views.values {
      if let wv = v as? MacWorldView, wv.surfaceName == target {
        wv.sendCommand(msg)
      }
    }
  }
}
@MainActor func closeMacWorldViews(_ host: SessionView) {
  for v in host.views.values {
    (v as? MacWorldView)?.closeHandle()
  }
}
@MainActor func forwardMacWorldKey(_ host: SessionView, event: NSEvent, down: Bool) -> Bool {
  for v in host.views.values {
    if let wv = v as? MacWorldView, !wv.isHiddenOrHasHiddenAncestor, wv.sendKeyEvent(event, down: down) {
      return true
    }
  }
  return false
}
@MainActor func macWorldsMounted(_ host: SessionView) -> Bool {
  host.views.values.contains { $0 is MacWorldView }
}
"#,
        );
        if selected.archive_plan.development {
            swift.push_str(
                r#"@MainActor func enableMacWorldSnapshot(_ handle: OpaquePointer, offscreenProbe: Bool) {
  exact_world_enable_snapshot(handle, offscreenProbe)
}
@MainActor func readMacWorldSnapshot(_ handle: OpaquePointer, _ outW: UnsafeMutablePointer<UInt32>, _ outH: UnsafeMutablePointer<UInt32>, _ outGen: UnsafeMutablePointer<UInt64>, _ buf: UnsafeMutablePointer<UInt8>?, _ cap: Int) -> Int {
  exact_world_take_snapshot(handle, outW, outH, outGen, buf, cap)
}
@MainActor func macWorldsPendingSnapshot(_ host: SessionView) -> Bool {
  for v in host.views.values {
    if let wv = v as? MacWorldView, !wv.isHiddenOrHasHiddenAncestor, wv.snapshotGeneration() == 0 {
      return true
    }
  }
  return false
}
@MainActor func prepareMacWorldSnapshot(_ view: NSView) -> Bool {
  (view as? MacWorldView)?.installSnapshotStillLayer() ?? false
}
@MainActor func cleanupMacWorldSnapshot(_ view: NSView) {
  (view as? MacWorldView)?.removeSnapshotStillLayer()
}
@inline(__always) func macWorldSnapshotSupported() -> Bool { true }
"#,
            );
        } else {
            swift.push_str(
                r#"@inline(__always) func enableMacWorldSnapshot(_ handle: OpaquePointer, offscreenProbe: Bool) {}
@inline(__always) func readMacWorldSnapshot(_ handle: OpaquePointer, _ outW: UnsafeMutablePointer<UInt32>, _ outH: UnsafeMutablePointer<UInt32>, _ outGen: UnsafeMutablePointer<UInt64>, _ buf: UnsafeMutablePointer<UInt8>?, _ cap: Int) -> Int { 0 }
@inline(__always) func macWorldsPendingSnapshot(_ host: SessionView) -> Bool { false }
@inline(__always) func prepareMacWorldSnapshot(_ view: NSView) -> Bool { false }
@inline(__always) func cleanupMacWorldSnapshot(_ view: NSView) {}
@inline(__always) func macWorldSnapshotSupported() -> Bool { false }
"#,
            );
        }
    } else {
        swift.push_str(
            r#"@inline(__always) func isWorldSceneKind(_ kind: UInt32) -> Bool { false }
@inline(__always) func makeMacWorldView() -> NSView { SceneBoxView(nodeId: 0, frame: .zero) }
@inline(__always) func isMacWorldView(_ view: NSView) -> Bool { false }
@inline(__always) func configureMacWorldView(_ view: NSView, _ id: UInt32, _ snapshot: Snapshot, _ host: SessionView, _ testId: String?) -> Bool { false }
@inline(__always) func drainMacWorldCommands(_ host: SessionView) {}
@inline(__always) func closeMacWorldViews(_ host: SessionView) {}
@inline(__always) func forwardMacWorldKey(_ host: SessionView, event: NSEvent, down: Bool) -> Bool { false }
@inline(__always) func macWorldsMounted(_ host: SessionView) -> Bool { false }
@inline(__always) func macWorldsPendingSnapshot(_ host: SessionView) -> Bool { false }
@inline(__always) func prepareMacWorldSnapshot(_ view: NSView) -> Bool { false }
@inline(__always) func cleanupMacWorldSnapshot(_ view: NSView) {}
@inline(__always) func macWorldSnapshotSupported() -> Bool { false }
"#,
        );
    }
}

fn emit_form_control_links(selected: &SelectedPlan, swift: &mut String) {
    if selected.form_controls && selected.native_hints {
        let picker = selected.archive_plan.date_picker;
        if picker {
            swift.push_str(PICKER_VALUE);
            swift.push_str(include_str!("../swift/MacDatePicker.swift"));
        }
        swift.push_str(&format!(
            "let macFormCheckedMask: UInt32 = {}\n",
            exact_scene::state::CHECKED
        ));
        swift.push_str(
            r#"@inline(__always) func isFormControlSceneKind(_ kind: UInt32) -> Bool {
  kind == SceneKind.select.rawValue
    || kind == SceneKind.checkbox.rawValue
    || kind == SceneKind.switch.rawValue
    || kind == SceneKind.range.rawValue
"#,
        );
        if picker {
            swift.push_str(
                "    || kind == SceneKind.date.rawValue || kind == SceneKind.time.rawValue\n",
            );
        }
        swift.push_str(
            r#"}
@MainActor func makeMacFormControlView(_ id: UInt32, kind: UInt32, host: SessionView) -> NSView {
  switch kind {
"#,
        );
        if picker {
            swift.push_str("  case SceneKind.date.rawValue, SceneKind.time.rawValue: return MacDatePicker(frame: .zero)\n");
        }
        swift.push_str(
            r#"  case SceneKind.select.rawValue:
    let v = SceneSelectView(nodeId: id, frame: .zero)
    v.host = host
    return v
  case SceneKind.checkbox.rawValue:
    let v = SceneCheckboxView(nodeId: id, frame: .zero)
    v.host = host
    return v
  case SceneKind.switch.rawValue:
    let v = SceneSwitchView(nodeId: id, frame: .zero)
    v.host = host
    return v
  case SceneKind.range.rawValue:
    let v = SceneRangeView(nodeId: id, frame: .zero)
    v.host = host
    return v
  default:
    return SceneBoxView(nodeId: id, frame: .zero)
  }
}
@MainActor func matchesMacFormControlView(_ view: NSView, kind: UInt32) -> Bool {
  switch kind {
  case SceneKind.select.rawValue: return view is SceneSelectView
  case SceneKind.checkbox.rawValue: return view is SceneCheckboxView
  case SceneKind.switch.rawValue: return view is SceneSwitchView
  case SceneKind.range.rawValue: return view is SceneRangeView
"#,
        );
        if picker {
            swift.push_str("  case SceneKind.date.rawValue, SceneKind.time.rawValue: return view is MacDatePicker\n");
        }
        swift.push_str(
            r#"  default: return false
  }
}
@MainActor func isMacFormControlView(_ view: NSView) -> Bool {
  macFormControlNodeId(view) != nil
}
@MainActor func macFormControlNodeId(_ view: NSView) -> UInt32? {
  if let v = view as? SceneSelectView { return v.nodeId }
  if let v = view as? SceneCheckboxView { return v.nodeId }
  if let v = view as? SceneSwitchView { return v.nodeId }
  if let v = view as? SceneRangeView { return v.nodeId }
"#,
        );
        if picker {
            swift.push_str("  if let v = view as? MacDatePicker { return v.nodeId }\n");
        }
        swift.push_str(
            r#"  return nil
}
@MainActor func macFocusTargetView(_ view: NSView) -> NSView {
  if let s = view as? SceneSelectView { return s.popup }
  if let c = view as? SceneCheckboxView { return c.button }
  if let t = view as? SceneSwitchView { return t.toggle }
  if let r = view as? SceneRangeView { return r.slider }
  return (view as? NSScrollView)?.documentView ?? view
}
@MainActor func resetRecycledMacFormControl(_ view: NSView, newId: UInt32) {
  if let v = view as? SceneSelectView { v.resetForRecycle(newId: newId) }
  else if let v = view as? SceneCheckboxView { v.resetForRecycle(newId: newId) }
  else if let v = view as? SceneSwitchView { v.resetForRecycle(newId: newId) }
  else if let v = view as? SceneRangeView { v.resetForRecycle(newId: newId) }
"#,
        );
        if picker {
            swift.push_str(
                "  else if let v = view as? MacDatePicker { v.resetForRecycle(newId: newId) }\n",
            );
        }
        swift.push_str(
            r#"}
@MainActor func scriptMacSelectControl(_ view: NSView, _ value: String) -> Bool {
  (view as? SceneSelectView)?.selectValueFromScript(value) ?? false
}
@MainActor func scriptMacToggleControl(_ view: NSView) -> Bool {
  if let v = view as? SceneCheckboxView { v.toggleFromScript(); return true }
  if let v = view as? SceneSwitchView { v.toggleFromScript(); return true }
  return false
}
@MainActor func scriptMacRangeControl(_ view: NSView, _ value: String) -> Bool {
  (view as? SceneRangeView)?.setValueFromScript(value) ?? false
}
@MainActor func configureMacFormControlView(
  _ view: NSView, _ id: UInt32, _ node: ExactSceneNode, _ snapshot: Snapshot, _ host: SessionView,
  _ disabled: Bool, _ inert: Bool, _ testId: String?
) -> Bool {
  guard isFormControlSceneKind(node.kind) else { return false }
  let off = disabled || inert
  if let control = macFocusTargetView(view) as? NSControl, control.isEnabled == off {
    host.keyViewLoopDirty = true
  }
  let label = snapshot.name(id)
"#,
        );
        if picker {
            swift.push_str(
                r#"  if let picker = view as? MacDatePicker {
    picker.configure(host, id, snapshot, off, label, testId)
    return true
  }
"#,
            );
        }
        swift.push_str(
            r#"
  let authored: ExactSceneAuthored? = snapshot.row(id, .authored)
  let fc: ExactSceneFormControl? = snapshot.row(id, .formcontrol)
  if let sel = view as? SceneSelectView {
    sel.host = host
    sel.configure(snapshot: snapshot, disabled: off, label: label, testId: testId)
    return true
  }
  let flags = fc?.flags ?? 0
  let checked = (flags & 1) != 0 || ((authored?.state ?? 0) & macFormCheckedMask) != 0
  if let cb = view as? SceneCheckboxView {
    cb.host = host
    let mixed = (flags & (1 << 1)) != 0
    cb.configure(checked: checked, indeterminate: mixed, disabled: off, label: label, testId: testId)
    return true
  }
  if let sw = view as? SceneSwitchView {
    sw.host = host
    sw.configure(checked: checked, disabled: off, label: label, testId: testId)
    return true
  }
  if let rg = view as? SceneRangeView {
    rg.host = host
    let hasBounds = ((fc?.flags ?? 0) & (1 << 2)) != 0
    let minVal = hasBounds ? Double(fc?.min ?? 0) : 0.0
    let maxVal = hasBounds ? Double(fc?.max ?? 100) : 100.0
    let val = hasBounds ? Double(fc?.value ?? 50) : ((minVal + maxVal) * 0.5)
    rg.configure(
      value: val, min: minVal, max: maxVal, disabled: off, label: label, testId: testId)
    return true
  }
  return false
}
"#,
        );
    } else {
        swift.push_str(
            r#"@inline(__always) func isFormControlSceneKind(_ kind: UInt32) -> Bool { false }
@inline(__always) func makeMacFormControlView(_ id: UInt32, kind: UInt32, host: SessionView) -> NSView { SceneBoxView(nodeId: id, frame: .zero) }
@inline(__always) func matchesMacFormControlView(_ view: NSView, kind: UInt32) -> Bool { false }
@inline(__always) func isMacFormControlView(_ view: NSView) -> Bool { false }
@inline(__always) func macFormControlNodeId(_ view: NSView) -> UInt32? { nil }
@inline(__always) func macFocusTargetView(_ view: NSView) -> NSView { (view as? NSScrollView)?.documentView ?? view }
@inline(__always) func resetRecycledMacFormControl(_ view: NSView, newId: UInt32) {}
@inline(__always) func scriptMacSelectControl(_ view: NSView, _ value: String) -> Bool { false }
@inline(__always) func scriptMacToggleControl(_ view: NSView) -> Bool { false }
@inline(__always) func scriptMacRangeControl(_ view: NSView, _ value: String) -> Bool { false }
@inline(__always) func configureMacFormControlView(
  _ view: NSView, _ id: UInt32, _ node: ExactSceneNode, _ snapshot: Snapshot, _ host: SessionView,
  _ disabled: Bool, _ inert: Bool, _ testId: String?
) -> Bool { false }
"#,
        );
    }
}

fn emit_box_shadow_links(selected: &SelectedPlan, swift: &mut String) {
    if selected.box_shadow && selected.native_hints {
        swift.push_str(
            r#"@MainActor private func macBoxShadowHost(_ host: SessionView) -> MacBoxShadowHost {
  if let existing = host.boxShadowHostStorage as? MacBoxShadowHost { return existing }
  let created = MacBoxShadowHost()
  host.boxShadowHostStorage = created
  return created
}
@MainActor func applyAppBoxShadow(_ view: NSView, _ id: UInt32, _ snapshot: Snapshot, _ host: SessionView) {
  macBoxShadowHost(host).sync(view, id, snapshot, host)
}
@MainActor func retireAppBoxShadow(_ host: SessionView, _ id: UInt32) {
  (host.boxShadowHostStorage as? MacBoxShadowHost)?.retire(id)
}
@MainActor func isAppOuterShadowCarrier(_ host: SessionView, _ view: NSView) -> Bool {
  (host.boxShadowHostStorage as? MacBoxShadowHost)?.isShadowCarrier(view) ?? false
}
@MainActor func appOuterShadowCarriers(_ host: SessionView, _ id: UInt32) -> [NSView] {
  (host.boxShadowHostStorage as? MacBoxShadowHost)?.outerCarriers(for: id) ?? []
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func applyAppBoxShadow(_ view: NSView, _ id: UInt32, _ snapshot: Snapshot, _ host: SessionView) {}\n\
             @inline(__always) func retireAppBoxShadow(_ host: SessionView, _ id: UInt32) {}\n\
             @inline(__always) func isAppOuterShadowCarrier(_ host: SessionView, _ view: NSView) -> Bool { false }\n\
             @inline(__always) func appOuterShadowCarriers(_ host: SessionView, _ id: UInt32) -> [NSView] { [] }\n",
        );
    }
}

fn emit_shortcut_and_context_menu_links(selected: &SelectedPlan, swift: &mut String) {
    let has_menu_host =
        selected.dialogs || selected.menus || selected.shortcuts || selected.context_menus;
    if has_menu_host && selected.native_hints {
        swift.push_str(
            r#"func appMenuAllowsBack(_ host: SessionView) -> Bool {
  (host.menuHostStorage as? MacMenuHost)?.allowsBack ?? true
}
func dispatchAppMenuKeyEquivalent(_ host: SessionView, _ event: NSEvent) -> Bool {
  (host.menuHostStorage as? MacMenuHost)?.dispatchKeyEquivalent(event) ?? false
}
func dispatchAppShortcutSpec(_ host: SessionView, _ spec: String) -> Bool {
  guard let menus = host.menuHostStorage as? MacMenuHost, let chord = MacKeyChord.parse(spec)
  else { return false }
  return menus.dispatchShortcut(chord)
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func appMenuAllowsBack(_ host: SessionView) -> Bool { true }\n\
             @inline(__always) func dispatchAppMenuKeyEquivalent(_ host: SessionView, _ event: NSEvent) -> Bool { false }\n\
             @inline(__always) func dispatchAppShortcutSpec(_ host: SessionView, _ spec: String) -> Bool { false }\n",
        );
    }

    if selected.context_menus && selected.native_hints {
        swift.push_str(
            r#"func snapshotContextMenuTarget(_ snapshot: Snapshot, _ id: UInt32) -> UInt32? {
  let row: ExactSceneContextMenu? = snapshot.row(id, .contextmenu)
  return row.map(\.target)
}
func appContextTarget(_ snapshot: Snapshot, _ node: ExactSceneNode) -> Bool {
  node.flags & SceneFlag.nativeContextMenu != 0 || snapshotContextMenuTarget(snapshot, node.node) != nil
}
func appContextHit(_ host: SessionView, _ point: NSPoint) -> NSView? {
  guard let menus = host.menuHostStorage as? MacMenuHost else { return nil }
  menus.locatingOwner = true
  defer { menus.locatingOwner = false }
  return host.contentHit(at: point)
}
func appContextClick(_ box: SceneBoxView) -> Bool {
  NSApp.currentEvent?.type == .rightMouseDown
    || (box.enclosingSessionView()?.menuHostStorage as? MacMenuHost)?.locatingOwner == true
}
func requestAppContextMenu(_ host: SessionView, _ id: UInt32, _ point: NSPoint) -> Bool {
  (host.menuHostStorage as? MacMenuHost)?.requestMenu(for: id, at: point) ?? false
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func snapshotContextMenuTarget(_ snapshot: Snapshot, _ id: UInt32) -> UInt32? { nil }\n\
             @inline(__always) func appContextTarget(_ snapshot: Snapshot, _ node: ExactSceneNode) -> Bool { false }\n\
             @inline(__always) func appContextHit(_ host: SessionView, _ point: NSPoint) -> NSView? { nil }\n\
             @inline(__always) func appContextClick(_ box: SceneBoxView) -> Bool { false }\n\
             @inline(__always) func requestAppContextMenu(_ host: SessionView, _ id: UInt32, _ point: NSPoint) -> Bool { false }\n",
        );
    }
    if selected.collects_menu_rows() {
        swift.push_str(
            r#"func collectAppContextMenuItems(
  _ snapshot: Snapshot, _ menuId: UInt32
) -> [(title: String, nodeId: UInt32, enabled: Bool, destructive: Bool, checked: Bool)] {
  var items: [(title: String, nodeId: UInt32, enabled: Bool, destructive: Bool, checked: Bool)] = []
  for sub in snapshot.subtree([menuId]) where sub != menuId {
    guard let sn = snapshot.node(sub) else { continue }
    let role = snapshot.role(sub)
    let part: ExactSceneDialogPart? = snapshot.row(sub, .dialogpart)
    if role == .separator {
      items.append((title: "-", nodeId: 0, enabled: false, destructive: false, checked: false))
      continue
    }
    let isMenuAction =
      part?.part == 4
      || role == .menuitem
      || role == .menuitemcheckbox
      || role == .menuitemradio
    guard isMenuAction else { continue }
    let label = snapshot.name(sub).isEmpty ? snapshot.text(sub) : snapshot.name(sub)
    let destructive = (part?.style ?? 0) == 2
    let enabled = (sn.flags & SceneFlag.disabled) == 0 && !snapshot.inert(sub)
    let authored: ExactSceneAuthored? = snapshot.row(sub, .authored)
    let checked = ((authored?.state ?? 0) & macChoiceMask) != 0
    items.append((
      title: label.isEmpty ? "Action" : label, nodeId: sub, enabled: enabled,
      destructive: destructive, checked: checked))
  }
  return items
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func collectAppContextMenuItems(_ snapshot: Snapshot, _ menuId: UInt32) -> [(title: String, nodeId: UInt32, enabled: Bool, destructive: Bool, checked: Bool)] { [] }\n",
        );
    }
}

fn emit_multi_window_and_host_command_links(
    selected: &SelectedPlan,
    header: &mut String,
    swift: &mut String,
) {
    if selected.window_commands {
        swift.push_str(include_str!("../swift/WindowCommands.swift"));
    } else {
        swift.push_str(
            "@inline(__always) func applyMacWindowCommand(_ host: SessionView, _ kind: UInt32, _ arg: UInt32) {}\n",
        );
    }
    let retains_window = selected.keep_running || selected.status_items || selected.accessory;
    swift.push_str(if selected.accessory {
        "let macAccessory = Bundle.main.object(forInfoDictionaryKey: \"LSUIElement\") as? Bool == true\n"
    } else {
        "let macAccessory = false\n"
    });
    if retains_window {
        swift.push_str(include_str!("../swift/KeptWindow.swift"));
    } else {
        swift.push_str(
            r#"struct MacKeptWindow {
  var active: Bool { false }
  var restores: UInt16 { 0 }
}
@inline(__always) func settleMacAccessory(_ host: SessionView) {}
@inline(__always) func hideMacWindowIfKept(_ window: ExactWindow) -> Bool { false }
@inline(__always) func clearMacReopen(_ window: ExactWindow) {}
"#,
        );
    }
    let has_registry = selected.nav_chrome
        || selected.material
        || selected.router
        || selected.multi_window
        || selected.workspace;
    if has_registry {
        swift.push_str(
            r#"func registerAppWindow(_ app: ExactMacAppDelegate, _ win: ExactWindow, sessionId: UInt64 = 1) {
  let reg = (app.windowRegistryStorage as? MacWindowRegistry) ?? MacWindowRegistry()
  reg.appHandle = app.appHandle
  app.windowRegistryStorage = reg
  _ = reg.register(win, sessionId: sessionId)
}
func applyAppSchemeToRegistry(_ app: ExactMacAppDelegate, _ scheme: UInt8) -> Bool {
  guard let reg = app.windowRegistryStorage as? MacWindowRegistry else { return false }
  reg.applyAppSchemeToAllWindows(scheme)
  return true
}
func appLiveWindowCount(_ app: ExactMacAppDelegate?) -> Int {
  (app?.windowRegistryStorage as? MacWindowRegistry)?.liveCount ?? 1
}
"#,
        );
    } else {
        let install = if retains_window {
            "win.delegate = app"
        } else {
            ""
        };
        swift.push_str(&format!(
            "@inline(__always) func registerAppWindow(_ app: ExactMacAppDelegate, _ win: ExactWindow, sessionId: UInt64 = 1) {{ {install} }}\n"
        ));
        swift.push_str(
            "@inline(__always) func applyAppSchemeToRegistry(_ app: ExactMacAppDelegate, _ scheme: UInt8) -> Bool { false }\n\
             @inline(__always) func appLiveWindowCount(_ app: ExactMacAppDelegate?) -> Int { 1 }\n",
        );
    }

    // A URL opens Core immediately. Captured windows also open "/" for null links.
    swift.push_str(&format!(
        "let macWindowOpensAtCreation = {}\n",
        !selected.worker_engine && !selected.system_scheme
    ));
    if selected.multi_window && !selected.origin {
        swift.push_str(
            r#"func closeAuxiliarySessions(_ app: ExactMacAppDelegate) {
  (app.windowRegistryStorage as? MacWindowRegistry)?.teardownAuxiliarySessions()
}
func createMacExactApp(_ planData: Data) -> UnsafeMutableRawPointer? {
  planData.withUnsafeBytes { buf in
    exact_app_create(buf.bindMemory(to: UInt8.self).baseAddress, buf.count)
  }
}
func destroyMacExactApp(_ app: UnsafeMutableRawPointer) {
  exact_app_destroy(app)
}
func findAppWindowByTarget(_ app: UnsafeMutableRawPointer?, _ targetId: String) -> UInt64 {
  guard let app else { return 0 }
  let bytes = Array(targetId.utf8)
  return bytes.withUnsafeBufferPointer {
    exact_app_find_window_by_target(app, $0.baseAddress, $0.count)
  }
}
"#,
        );
        if !selected.worker_engine {
            swift.push_str(
                r#"private final class MacWindowWakeBox {
  weak var view: SessionView?
  init(_ view: SessionView) { self.view = view }
}
"#,
            );
        }
        swift.push_str(
            r#"func createAppSessionInApp(
  _ host: SessionView, _ owner: UnsafeMutableRawPointer, _ id: UInt64,
  _ primary: Bool, _ rooted: Bool, _ w: Float, _ h: Float, _ font: Float, _ url: String
) -> UnsafeMutableRawPointer? {
"#,
        );
        if selected.window_name {
            header.push_str("void *exact_app_for_window(void *, const uint8_t *, size_t);\n");
            swift.push_str(
                r#"  guard let delegate = NSApp.delegate as? ExactMacAppDelegate,
    let registry = delegate.windowRegistryStorage as? MacWindowRegistry else { return nil }
  let launch = primary ? nil : Array(registry.windowName(id).utf8).withUnsafeBufferPointer {
    exact_app_for_window(owner, $0.baseAddress, $0.count)
  }
  guard primary || launch != nil else { return nil }
  defer { if let launch { exact_app_destroy(launch) } }
  let app = launch ?? owner
"#,
            );
        } else {
            swift.push_str("  let app = owner\n");
        }
        let intent = if selected.worker_engine {
            header.push_str("void *exact_worker_create_mac_window(void *, uint64_t, bool, bool, float, float, float, void *, ExactWorkerCtxCreate, ExactWorkerCtxDrop, ExactWorkerStyledMeasure);\n");
            header.push_str("uint32_t exact_worker_take_window_intent(void *, const uint8_t **, size_t *, const uint8_t **, size_t *, bool *, uint64_t *);\n");
            if selected.worker_needs_faces() {
                let custom = if selected.custom_fonts {
                    "MacCustomFontRegistry().resolve"
                } else {
                    "nil"
                };
                swift.push_str(&format!(r#"  let seed = MacFontSeed(custom: {custom}, weights: {weights:?}, families: {families})
  return exact_worker_create_mac_window(app, id, primary, rooted, w, h, font, Unmanaged.passRetained(seed).toOpaque(), nil, dropMacFontSeed, measureMacFontSeed)
}}
"#, weights = selected.worker_font_weights, families = selected.font_families));
            } else {
                swift.push_str(r#"  return exact_worker_create_mac_window(app, id, primary, rooted, w, h, font, nil, createWorkerCoreTextContext, dropWorkerCoreTextContext, measureWorkerCoreText)
}
"#);
            }
            "exact_worker_take_window_intent"
        } else {
            swift.push_str(
                r#"  let wakeBox = Unmanaged.passRetained(MacWindowWakeBox(host)).toOpaque()
  let wakeFn: @convention(c) (UnsafeMutableRawPointer?) -> Void = { ctx in
    guard let ctx else { return }
    let box = Unmanaged<MacWindowWakeBox>.fromOpaque(ctx).takeUnretainedValue()
    DispatchQueue.main.async { [weak box] in
      box?.view?.take()
    }
  }
  let wakeDrop: @convention(c) (UnsafeMutableRawPointer?) -> Void = { ctx in
    guard let ctx else { return }
    Unmanaged<MacWindowWakeBox>.fromOpaque(ctx).release()
  }
  let bytes = macWindowOpensAtCreation ? Array(url.utf8) : []
  return bytes.withUnsafeBufferPointer { buf in
    exact_session_create_styled_in_app(
      app, id, primary, rooted, w, h, font, measureStyledTextMac, appLinks(macWindowOpensAtCreation),
      buf.baseAddress, buf.count, wakeBox, wakeFn, wakeDrop)
  }
}
"#,
            );
            "exact_session_take_window_intent"
        };
        swift.push_str(
            r#"func drainAppWindowIntents(_ host: SessionView) {
  guard let session = host.session, let app = NSApp.delegate as? ExactMacAppDelegate,
    let registry = app.windowRegistryStorage as? MacWindowRegistry,
    registry.checkOpening(host, epoch: exact_app_auth_epoch(host.appHandle))
  else { return }
  while true {
    var urlPtr: UnsafePointer<UInt8>?
    var urlLen = 0
    var tgtPtr: UnsafePointer<UInt8>?
    var tgtLen = 0
    var flag = false
    var epoch: UInt64 = 0
    let kind = "#,
        );
        swift.push_str(intent);
        swift.push_str(r#"(
      session, &urlPtr, &urlLen, &tgtPtr, &tgtLen, &flag, &epoch)
    if kind == 0 { break }
    guard epoch == exact_app_auth_epoch(host.appHandle) else { continue }
    if kind == 1 {
      let url = urlPtr.map { String(decoding: UnsafeBufferPointer(start: $0, count: urlLen), as: UTF8.self) } ?? "/"
      let target = tgtPtr.map { String(decoding: UnsafeBufferPointer(start: $0, count: tgtLen), as: UTF8.self) }
      registry.appHandle = app.appHandle
      _ = registry.openAuxiliaryWindow(
        planData: app.planData, url: url, title: host.window?.title ?? "Exact",
        size: host.bounds.size.width > 100 ? host.bounds.size : NSSize(width: 680, height: 500),
        targetId: target?.isEmpty == true ? nil : target, reuse: flag, epoch: epoch)
    } else if kind == 2 {
      if !host.isPrimaryWindow {
        if flag { host.window?.close() } else { host.window?.performClose(nil) }
        return
      }
    }
  }
}
"#,
        );
    } else {
        swift.push_str(
            r#"@inline(__always) func createMacExactApp(_ planData: Data) -> UnsafeMutableRawPointer? { nil }
@inline(__always) func closeAuxiliarySessions(_: ExactMacAppDelegate) {}
@inline(__always) func destroyMacExactApp(_ app: UnsafeMutableRawPointer) {}
@inline(__always) func findAppWindowByTarget(_ app: UnsafeMutableRawPointer?, _ targetId: String) -> UInt64 { 0 }
@inline(__always) func createAppSessionInApp(_ host: SessionView, _ app: UnsafeMutableRawPointer, _ id: UInt64, _ primary: Bool, _ rooted: Bool, _ w: Float, _ h: Float, _ font: Float, _ url: String) -> UnsafeMutableRawPointer? { nil }
@inline(__always) func drainAppWindowIntents(_ host: SessionView) {}
"#,
        );
    }

    if selected.replace_text {
        swift.push_str(include_str!(
            "../../../apple/selection/TextReplacement.swift"
        ));
        swift.push_str(include_str!("../swift/ReplaceText.swift"));
        swift.push_str(if selected.field_selection {
            include_str!("../swift/SelectionReplacement.swift")
        } else {
            include_str!("../swift/PlainReplacement.swift")
        });
    } else {
        swift.push_str("struct MacTextReplacement {\n  init(_ host: SessionView, _ ids: @autoclosure () -> [UInt32]) {}\n  func owns(_ id: UInt32, _ generation: UInt32) -> Bool { false }\n  @inline(__always) func consume(_ host: SessionView, _ kind: UInt32, _ arg: UInt32) -> Bool { false }\n}\n");
    }
    if selected.select_text {
        swift.push_str(
            r#"@MainActor func selectMacFieldText(_ host: SessionView, _ id: UInt32) {
  guard let field = appSearchField(host, id) ?? host.views[id], macFieldNodeId(field) == id,
    let owner = macInputWindow(host),
    (owner.firstResponder as? NSTextView)?.hasMarkedText() != true,
    host.focusMacNodeById(id, notifyEngine: true),
    let editor = owner.firstResponder as? NSTextView, host.activeFocusedMacNodeId() == id,
    !editor.hasMarkedText()
  else { return }
  editor.selectAll(nil)
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func selectMacFieldText(_ host: SessionView, _ id: UInt32) {}\n",
        );
    }
    if selected.prepare_editor {
        swift.push_str(
            r#"struct AppEditorIdle {
  static let enabled = true
  var pending: MacEditorWait?
  func activity() { pending?.postpone() }
}

@MainActor func prepareMacShortcutEditor(_ host: SessionView) {
  guard host.isWindowKey, host.firstFrameTime != nil, let window = host.window,
    window.fieldEditor(false, for: nil) == nil
  else { return }
  let wait = MacEditorWait()
  host.editorIdle.pending = wait
  wait.schedule(host, window)
}

final class MacEditorWait {
  private var deadline = DispatchTime.now() + .milliseconds(100)

  func postpone() { deadline = .now() + .milliseconds(100) }

  @MainActor func schedule(_ host: SessionView, _ window: NSWindow) {
    DispatchQueue.main.asyncAfter(deadline: deadline) { [weak self, weak host, weak window] in
      guard self != nil else { return }
      let idle = CFRunLoopObserverCreateWithHandler(
        nil, CFRunLoopActivity.beforeWaiting.rawValue, false, CFIndex.max
      ) { [weak self, weak host, weak window] _, _ in
        guard let self, let host, let window, !host.retired, host.isWindowKey,
          host.window === window
        else { return }
        // The run loop can wait between keys or scroll events. Move the
        // deadline on input, but keep only one wake pending for the window.
        if self.deadline > .now() {
          self.schedule(host, window)
          return
        }
        host.editorIdle.pending = nil
        guard window.firstResponder === host || window.firstResponder === window,
          window.fieldEditor(false, for: nil) == nil,
          let editor = window.fieldEditor(true, for: nil) as? NSTextView,
          editor.delegate == nil, editor.window == nil, editor.string.isEmpty
        else { return }
        // Initialize cursor services without attaching the editor or moving focus.
        editor.setSelectedRange(NSRange(location: 0, length: 0))
        host.prepareDialogGlass()
      }
      CFRunLoopAddObserver(CFRunLoopGetMain(), idle, .defaultMode)
    }
  }
}
"#,
        );
    } else {
        swift.push_str(
            r#"struct AppEditorIdle {
  static let enabled = false
  @inline(__always) func activity() {}
}
@inline(__always) func prepareMacShortcutEditor(_ host: SessionView) {}
"#,
        );
    }
    if selected.opening_keys {
        swift.push_str(
            r#"struct AppOpeningKeys {
  private var events: [NSEvent]? = []
  var isOpening: Bool { events != nil }

  mutating func cancel() {
    events?.removeAll()
  }

  mutating func stop() {
    events = nil
  }

  @MainActor mutating func hold(_ event: NSEvent, _ host: SessionView) -> Bool {
    guard events != nil else { return false }
    switch event.type {
    case .keyDown, .keyUp:
      guard !host.retired, host.isWindowKey, event.window == nil || event.window === host.window
      else { return false }
      events?.append(event)
      resume(host)
      return true
    case .leftMouseDown, .rightMouseDown, .otherMouseDown:
      if host.firstFrameTime == nil { cancel() } else { stop() }
    default:
      break
    }
    return false
  }

"#,
        );
        let archive = &selected.archive_plan;
        if archive.mac_store.is_some() && !archive.ibex_carrier {
            swift.push_str(
                r#"  private var storeDeadline: DispatchTime?
  private var scheduled = false
  private var retrying = false

  @MainActor mutating func ready(_ host: SessionView) {
    // A local store can still be filling the first scene's placeholders.
    // Never hold typing for a native editor that already has focus.
    if host.window?.firstResponder is NSTextView { return deliver(host) }
    storeDeadline = .now() + .seconds(5)
    resume(host)
  }

  @MainActor mutating func resume(_ host: SessionView) {
    guard let deadline = storeDeadline, isOpening, !host.retired else { return }
    let idle = (host.callsStorage as? MacCalls).map { exact_mac_calls_idle($0.raw) } == true
    if DispatchTime.now() >= deadline || (idle && macEditsSettled(host, includingModules: false)) {
      storeDeadline = nil
      return deliver(host)
    }
    guard events?.isEmpty == false else { return }
    // Only a queued key needs a wake if local work never settles.
    if !scheduled {
      scheduled = true
      DispatchQueue.main.asyncAfter(deadline: deadline) { [weak host] in
        guard let host, host.openingKeys.storeDeadline != nil else { return }
        host.openingKeys.resume(host)
      }
    }
    // Store answers wake the window. An engine turn that changes no
    // views can finish silently after the last answer was delivered.
    guard idle, !retrying else { return }
    retrying = true
    DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(8)) { [weak host] in
      guard let host else { return }
      host.openingKeys.retrying = false
      host.openingKeys.resume(host)
    }
  }
"#,
            );
        } else {
            swift.push_str(
                r#"  @MainActor mutating func ready(_ host: SessionView) { deliver(host) }
  @inline(__always) func resume(_ host: SessionView) {}
"#,
            );
        }
        swift.push_str(
            r#"
  @MainActor private mutating func deliver(_ host: SessionView) {
    guard events?.isEmpty == false, let window = host.window else {
      stop()
      return
    }
    // Let the first scene finish applying autofocus and unwind before delivering native events.
    DispatchQueue.main.async { [weak host, weak window] in
      guard let host, let keys = host.openingKeys.events else { return }
      host.openingKeys.stop()
      guard let window else { return }
      for key in keys {
        guard !host.retired, host.isWindowKey, host.window === window else { return }
        if replayMacEdit(host, window, key) { continue }
        window.sendEvent(key)
      }
    }
  }
}
"#,
        );
    } else {
        swift.push_str(
            r#"struct AppOpeningKeys {
  @inline(__always) func cancel() {}
  @inline(__always) func stop() {}
  @inline(__always) func ready(_ host: SessionView) {}
  @inline(__always) func resume(_ host: SessionView) {}
}
"#,
        );
    }
    if selected.opening_keys && selected.field {
        swift.push_str(
            r#"// A replayed sendEvent bypasses AppKit's Edit menu. Keep the original event
// until focus settles, then validate the standard item against this window's editor.
@MainActor private func macStandardEdit(_ event: NSEvent) -> NSMenuItem? {
  guard event.type == .keyDown, event.modifierFlags.contains(.command),
    let key = event.charactersIgnoringModifiers,
    let menu = NSApp.mainMenu?.items.first(where: { $0.submenu?.title == "Edit" })?.submenu
  else { return nil }
  let flags = event.modifierFlags.intersection([.command, .option, .control])
  let equivalent = event.modifierFlags.contains(.shift) ? key.uppercased() : key.lowercased()
  return menu.items.first {
    $0.target == nil && $0.action != nil && $0.keyEquivalent == equivalent
      && $0.keyEquivalentModifierMask == flags
  }
}

extension ExactWindow {
  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    if super.performKeyEquivalent(with: event) { return true }
    guard let host = sessionView, host.openingKeys.isOpening || host.shortcutInput.hasPendingKey,
      let session = host.session, !host.retired, host.isWindowKey,
      event.window == nil || event.window === self, macStandardEdit(event) != nil
    else { return false }
    return host.openingKeys.hold(event, host) || host.shortcutInput.hold(event, session)
  }
}

@MainActor func replayMacEdit(_ host: SessionView, _ window: NSWindow, _ event: NSEvent) -> Bool {
  guard let item = macStandardEdit(event), let action = item.action else { return false }
  if let session = host.session, host.shortcutInput.hold(event, session) { return true }
  guard macInputWindow(host) === window, let editor = window.firstResponder as? NSTextView,
    editor.window === window, !editor.hasMarkedText()
  else { return false }
  if editor.performKeyEquivalent(with: event) { return true }
  if editor.validateMenuItem(item) { _ = editor.tryToPerform(action, with: item) }
  return true
}
"#,
        );
    } else if selected.opening_keys {
        swift.push_str(
            "@inline(__always) func replayMacEdit(_ host: SessionView, _ window: NSWindow, _ event: NSEvent) -> Bool { false }\n",
        );
    }
    if selected.ordered_keys {
        header.push_str("bool exact_worker_key_needs_wake(void *, uint64_t);\n");
        header.push_str("bool exact_worker_shortcut(void *, const ExactSceneTarget *, const ExactShownIdentity *, uint64_t);\n");
        swift.push_str(include_str!("../swift/WorkerShortcut.swift"));
    } else {
        swift.push_str(
            r#"struct AppShortcutInput {
  var hasPendingKey: Bool { false }
  @inline(__always) func cancel() {}
  @inline(__always) func hold(_ event: NSEvent, _ session: UnsafeMutableRawPointer) -> Bool { false }
  @inline(__always) func postKey(_ host: SessionView, _ session: UnsafeMutableRawPointer, _ target: ExactSceneTarget, _ snapshot: Snapshot, _ event: NSEvent, composing: Bool = false) -> Bool {
    postAppNativeEvent(session, target, 6, macKeyboardPayload(event, composing: composing), snapshot)
  }
  @inline(__always) func post(_ session: UnsafeMutableRawPointer, _ target: ExactSceneTarget, _ snapshot: Snapshot) -> Bool {
    postAppPress(session, target, snapshot)
  }
}
"#,
        );
    }

    if selected.pointer {
        swift.push_str(include_str!("../swift/Pointer.swift"));
    } else {
        swift.push_str(
            r#"struct MacPointerTarget {
  var hits: Bool { false }
  var listens: Bool { false }
}
struct MacPointerInput {
  @inline(__always) func route(_ host: SessionView, _ event: NSEvent, from sender: NSWindow? = nil) -> Bool { false }
  @inline(__always) func end(_ host: SessionView) {}
  @inline(__always) func revalidate(_ host: SessionView) {}
  @inline(__always) func cancel() {}
  @inline(__always) func moved(_ host: SessionView, _ event: NSEvent, _ hit: NSView?) {}
  @inline(__always) func cursor(_ hit: NSView?) -> NSCursor? { nil }
}
@inline(__always) func macHasPointerTarget(_ snapshot: Snapshot, _ id: UInt32) -> Bool { false }
@inline(__always) func applyMacPointerTarget(_ view: NSView, _ snapshot: Snapshot, _ id: UInt32) {}
"#,
        );
    }
    swift.push_str("extension ExactWindow {\n  override func sendEvent(_ event: NSEvent) {\n");
    if selected.opening_keys || selected.editor_keys || selected.pointer || selected.shortcuts {
        swift.push_str("    if let host = sessionView, let session = host.session {\n");
        if selected.opening_keys {
            swift.push_str("      if host.openingKeys.hold(event, host) { return }\n");
        }
        if selected.shortcuts {
            swift.push_str(
                r#"      // Window delivery bypasses the menu bar. Queue a matched command by identity
      // before a pending worker action can change which button owns the chord.
      if event.type == .keyDown, !event.modifierFlags.isDisjoint(with: [.command, .control, .option]),
        dispatchAppMenuKeyEquivalent(host, event)
      {
        return
      }
"#,
            );
        }
        swift.push_str(
            r#"      if host.shortcutInput.hold(event, session) { return }
      if host.pointerInput.route(host, event) { return }
      if routeAppEditorKey(host, self, event) { return }
    }
"#,
        );
    }
    swift.push_str(
        r#"    if let host = sessionView, handleContentTab(event, host, from: host) { return }
    super.sendEvent(event)
  }
}
"#,
    );
    if selected.editor_keys {
        if selected.key_capture {
            swift.push_str(r#"@MainActor func macEditorHasKeyCapture(_ host: SessionView, _ snapshot: Snapshot, _ id: UInt32) -> Bool {
  var parent = UInt32(exactly: snapshot.parent(id))
  while let at = parent, let node = snapshot.node(at) {
    if node.flags & (SceneFlag.keyCapture | SceneFlag.disabled) == SceneFlag.keyCapture {
      return appOpenDialogsCount(host) == 0 || isInsideOpenAppDialog(host, at, snapshot)
    }
    parent = UInt32(exactly: snapshot.parent(at))
  }
  return false
}
"#);
        } else {
            swift.push_str("@inline(__always) func macEditorHasKeyCapture(_ host: SessionView, _ snapshot: Snapshot, _ id: UInt32) -> Bool { false }\n");
        }
        swift.push_str(
            r#"struct MacEditorKeys {
  weak var delivered: NSEvent?
}
@MainActor func routeAppEditorKey(_ host: SessionView, _ window: NSWindow, _ event: NSEvent) -> Bool {
  guard event.type == .keyDown, event.window == nil || event.window === window,
    let editor = window.firstResponder as? NSTextView, macInputWindow(host) === window,
    let session = host.session, let snapshot = host.snapshot,
    let id = host.activeFocusedMacNodeId(), let node = snapshot.node(id),
    node.kind == SceneKind.field.rawValue, !snapshot.inert(id),
    node.flags & SceneFlag.disabled == 0,
    node.flags & SceneFlag.fieldKey != 0 || macEditorHasKeyCapture(host, snapshot, id)
  else { return false }
  let composing = editor.hasMarkedText()
  if appOpenDialogsCount(host) > 0 {
    guard isInsideOpenAppDialog(host, id, snapshot) else { return false }
    if !composing && event.keyCode == 53 {
      requestCloseTopmostAppDialog(host)
      return true
    }
  }
  let target = ExactSceneTarget(revision: snapshot.header.revision, node: id, generation: node.generation)
  guard host.shortcutInput.postKey(host, session, target, snapshot, event, composing: composing)
  else { return false }
  host.editorKeys.delivered = event
  host.take()
  // A search handler owns Escape. Native cancellation can revert the draft before
  // the worker returns its blur. The input method still owns marked text.
  return (!composing && event.keyCode == 53) || window.firstResponder !== editor
    || host.activeFocusedMacNodeId() != id
}
"#,
        );
    } else {
        swift.push_str(
            r#"struct MacEditorKeys { var delivered: NSEvent? { nil } }
@inline(__always) func routeAppEditorKey(_ host: SessionView, _ window: NSWindow, _ event: NSEvent) -> Bool { false }
"#,
        );
    }

    if selected.worker_engine
        && (selected.host_commands || selected.dialogs || selected.ordered_keys)
    {
        header.push_str("void *exact_worker_take_window_updates(void *, const ExactSceneAcknowledgement *, void *, void (*)(void *, uint32_t, uint32_t, bool, uint64_t, uint32_t));\n");
        header.push_str("void exact_worker_finish_window_updates(void *);\n");
        swift.push_str(include_str!("../swift/WorkerWindowUpdates.swift"));
        if !selected.dialogs {
            swift.push_str("@inline(__always) func applyWorkerDialog(_ host: SessionView, _ update: AppWindowUpdates.Update) {}\n");
        }
        let shortcut = if selected.ordered_keys {
            r#"  if update.kind == 9 {
    host.shortcutInput.finish(host, update.request)
    return
  }
"#
        } else {
            ""
        };
        let menu = if selected.context_menus && selected.dialogs {
            r#"  if update.kind == 4 {
    (host.menuHostStorage as? MacMenuHost)?.resolveMenu(update.request)
    return
  }
"#
        } else {
            ""
        };
        let apply = if selected.host_commands {
            "host.applyMacHostCommand(update.kind, update.arg, &reveal)"
        } else {
            ""
        };
        swift.push_str(&format!("@MainActor func applyWorkerHostCommand(_ host: SessionView, _ update: AppWindowUpdates.Update, _ reveal: inout MacReveal) {{\n{shortcut}{menu}  {apply}\n}}\n"));
    } else {
        swift.push_str("struct AppWindowUpdates { @inline(__always) func drain(_ host: SessionView, _ session: UnsafeMutableRawPointer) -> Bool { true } }\n");
    }

    if selected.host_commands && !selected.worker_engine && !selected.origin && !selected.no_std {
        let (take_sym, ack_sym) = if let Some(captured) = selected.captured {
            let prefix = captured.prefix();
            let t = format!("{prefix}take_host_commands");
            let a = format!("{prefix}acknowledge_host_commands");
            header.push_str(&format!(
                "uint32_t {t}(void *, void *, void (*)(void *, uint32_t, uint32_t));\n\
                 uint32_t {a}(void *, const ExactSceneAcknowledgement *, void *, void (*)(void *, uint32_t, uint32_t));\n"
            ));
            (t, a)
        } else {
            (
                "exact_session_take_host_commands".to_owned(),
                "exact_session_acknowledge_host_commands".to_owned(),
            )
        };
        swift.push_str(&format!(
            r#"func drainAppHostCommands(_ host: SessionView, _ session: UnsafeMutableRawPointer) {{
  var cmds: [(UInt32, UInt32)] = []
  _ = withUnsafeMutablePointer(to: &cmds) {{ buf in
    {take_sym}(session, buf) {{ ctx, kind, arg in
      ctx!.assumingMemoryBound(to: [(UInt32, UInt32)].self).pointee.append((kind, arg))
    }}
  }}
  if !cmds.isEmpty {{
    host.applyMacHostCommands(cmds)
  }}
}}
func acknowledgeAppHostCommands(_ host: SessionView, _ session: UnsafeMutableRawPointer, _ ack: inout ExactSceneAcknowledgement) {{
  var cmds: [(UInt32, UInt32)] = []
  _ = withUnsafeMutablePointer(to: &cmds) {{ buf in
    {ack_sym}(session, &ack, buf) {{ ctx, kind, arg in
      ctx!.assumingMemoryBound(to: [(UInt32, UInt32)].self).pointee.append((kind, arg))
    }}
  }}
  if !cmds.isEmpty {{
    host.applyMacHostCommands(cmds)
  }}
}}
"#
        ));
    } else if selected.worker_engine && selected.host_commands {
        swift.push_str(
            r#"@inline(__always) func drainAppHostCommands(_ host: SessionView, _ session: UnsafeMutableRawPointer) {}
@MainActor func acknowledgeAppHostCommands(_ host: SessionView, _ session: UnsafeMutableRawPointer, _ ack: inout ExactSceneAcknowledgement) {
  _ = host.windowUpdates.drain(host, session, &ack)
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func drainAppHostCommands(_ host: SessionView, _ session: UnsafeMutableRawPointer) {}\n\
             @inline(__always) func acknowledgeAppHostCommands(_ host: SessionView, _ session: UnsafeMutableRawPointer, _ ack: inout ExactSceneAcknowledgement) {}\n",
        );
    }
}
