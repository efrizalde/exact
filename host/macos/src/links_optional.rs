//! Optional AppKit host-feature link emitters (`Scroll`, `RowRecycle`, `Router`, `Dialogs`,
//! `Menus`, `Chrome`, `Href`, `Material`, `DragDrop`, `ColourScopes`; `LLP 1252`, `P9`).
//!
//! Unselected subsystems emit `@inline(__always)` no-ops so release binaries like `apps/hello`
//! compile and link strictly zero bytes of unused AppKit chrome/dialog/scroll/menu machinery.

use crate::build::SelectedPlan;
use contract_types::url::{allowed_schemes, UrlSink};

pub(crate) fn emit_optional_host_links(
    selected: &SelectedPlan,
    header: &mut String,
    swift: &mut String,
) {
    if selected.scroll && selected.scroll_geometry && !selected.origin {
        if selected.worker_engine {
            header.push_str("int32_t exact_worker_next_scroll_geometry(void *, size_t *, ExactContentOwnerId *, ExactSafeAreaInsets *);\nint32_t exact_worker_update_scroll_geometry(void *, uint64_t, ExactContentOwnerId, const ExactSafeAreaInsets *);\n");
            swift.push_str("let nextMacScrollGeometry = exact_worker_next_scroll_geometry\nlet exact_session_update_scroll_geometry = exact_worker_update_scroll_geometry\n");
        } else {
            swift.push_str(
                r#"
func nextMacScrollGeometry(_ session: UnsafeMutableRawPointer, _ cursor: inout Int,
  _ id: inout ExactContentOwnerId, _ prior: inout ExactSafeAreaInsets) -> Int32 {
  exact_session_next_scroll_geometry(session, &cursor, &id) ? 1 : 0
}
"#,
            );
        }
        swift.push_str(include_str!("../swift/ScrollGeometry.swift"));
    } else {
        swift.push_str(
            r#"
struct MacScrollGeometry {
  func schedule(_ host: SessionView, node: UInt32? = nil) {}
  func retry(_ host: SessionView) {}
}
"#,
        );
    }
    if selected.scroll {
        if let Some(captured) = selected
            .captured
            .filter(|_| selected.virtual_lists && !selected.origin)
        {
            let prefix = if selected.worker_engine {
                "exact_worker_"
            } else {
                captured.prefix()
            };
            header.push_str(&format!(
                "size_t {prefix}list_placement_v2(void *, uint32_t, double *, double *);\n"
            ));
            swift.push_str(&format!(
                "let appListPlacement = {prefix}list_placement_v2\n"
            ));
        } else {
            swift.push_str("func appListPlacement(_ session: UnsafeMutableRawPointer, _ node: UInt32, _ shift: UnsafeMutablePointer<Double>?, _ endSlack: UnsafeMutablePointer<Double>?) -> Int { 0 }\n");
        }
    }
    if selected.archive_plan.images && selected.symbol_paint {
        swift.push_str(exact_scene_images::SYMBOL_INK_SWIFT);
        swift.push_str(include_str!(
            "../../../apple/image-pipeline/SymbolPaint.swift"
        ));
    }
    if selected.focus_ring_override {
        swift.push_str(
            r#"@MainActor func syncMacFocusRing(_ view: NSView, _ flags: UInt32) {
  let suppress = flags & SceneFlag.suppressFocusRing != 0
  guard suppress || view.focusRingType == .none else { return }
  // A recycled control can move between declarations with different outlines.
  func apply(_ owner: NSView) {
    let normal: NSFocusRingType = owner is SceneControlView ? .exterior : .default
    let ring: NSFocusRingType = suppress ? .none : normal
    if owner.focusRingType != ring { owner.focusRingType = ring }
  }
  apply(view)
  let target = macFocusTargetView(view)
  if target !== view { apply(target) }
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func syncMacFocusRing(_ view: NSView, _ flags: UInt32) {}\n",
        );
    }
    if selected.field_keys {
        swift.push_str(
            r#"typealias MacKeyListeners = MacProjectionIndex<UInt32>
@MainActor func syncMacKeyListeners(
  _ host: SessionView, _ snapshot: Snapshot, _ revision: Revision,
  _ changed: Set<UInt32>, _ removed: [UInt32], _ reordered: Bool
) {
  var candidates = Set<UInt32>()
  for row in revision.nodes where row.flags & SceneFlag.fieldKey != 0 {
    candidates.insert(row.node)
  }
  if candidates.isEmpty && host.keyListeners.order.isEmpty { return }
  // Inherited availability is checked at dispatch. Only membership and order are cached.
  _ = host.keyListeners.update(
    whole: revision.header.whole != 0, candidates: candidates, changed: changed, removed: removed,
    reordered: reordered, refreshAll: false, roots: revision.children.prefix(Int(revision.header.roots)),
    inherits: false, parent: { snapshot.parent($0) }, children: snapshot.children
  ) { id in
    guard let node = snapshot.node(id), node.flags & SceneFlag.fieldKey != 0 else { return nil }
    return id
  }
}
"#,
        );
    } else {
        swift.push_str(
            r#"struct MacKeyListeners { var order: [UInt32] { [] } }
@inline(__always) func syncMacKeyListeners(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, _ changed: Set<UInt32>, _ removed: [UInt32], _ reordered: Bool) {}
"#,
        );
    }
    if selected.viewport && !selected.origin {
        let opening = if selected.worker_engine {
            selected.opening_cover.to_string()
        } else {
            "exact_session_viewport_cover(session)".to_owned()
        };
        swift.push_str(&format!(
            "func openingViewportCover(_ session: UnsafeMutableRawPointer) -> Bool {{ {opening} }}\n"
        ));
        if selected.window_content_insets || selected.screen_insets {
            let prefix = if selected.worker_engine {
                "exact_worker_"
            } else {
                selected.captured.map_or("exact_session_", |c| c.prefix())
            };
            header.push_str(
                "typedef struct { float x, y, width, height; } ExactWindowRect;\n\
                 typedef struct { ExactWindowRect session, content, display; ExactSafeAreaInsets content_safe; } ExactWindowFrames;\n"
            );
            header.push_str(&format!(
                "int32_t {prefix}resize_with_window_insets(void *, float, float, float, ExactSafeAreaInsets, bool, ExactSafeAreaInsets, bool, ExactSafeAreaInsets, const ExactWindowFrames *);\n"
            ));
            swift.push_str(&format!(
                "private let reportWindowInsets = {prefix}resize_with_window_insets\nprivate let readsWindowContent = {}\nprivate let readsScreen = {}\nprivate let readsNativeChain = {}\n",
                selected.window_content_insets, selected.screen_insets, selected.native_chain
            ));
            if selected.native_chain && selected.route_sheets && selected.captured.is_some() {
                header.push_str(&format!(
                    "typedef struct {{ ExactWindowRect pane, presenter, session, display; ExactSafeAreaInsets presenter_safe, session_safe, content, screen; uint32_t has_screen; }} ExactSheetGeometry;\n\
                     int32_t {prefix}update_sheet(void *, ExactContentOwnerId, const ExactOwnerSample *, const ExactSheetGeometry *);\n"
                ));
                swift.push_str(&format!("private let reportSheet = {prefix}update_sheet\n"));
                if selected.route_inspectors {
                    header.push_str(&format!("int32_t {prefix}update_column(void *, ExactContentOwnerId, const ExactOwnerSample *, const ExactSheetGeometry *, const ExactWindowFrames *);\n"));
                    swift.push_str(&format!(
                        "private let reportColumn = {prefix}update_column\n"
                    ));
                } else {
                    swift.push_str("private func reportColumn(_ h: UnsafeMutableRawPointer, _ id: ExactContentOwnerId, _ sample: UnsafePointer<ExactOwnerSample>, _ geometry: UnsafePointer<ExactSheetGeometry>, _ frames: UnsafePointer<ExactWindowFrames>) -> Int32 { -1 }\n");
                }
            }
            swift.push_str(include_str!("../swift/WindowInsets.swift"));
        } else {
            swift.push_str(include_str!("../swift/ViewInsets.swift"));
        }
        swift.push_str(include_str!("../swift/Viewport.swift"));
    } else {
        swift.push_str(
            r#"
@MainActor struct AppViewport {
  let opening = false
  private var lastSize: CGSize = .zero

  mutating func start(_ view: SessionView, _ session: UnsafeMutableRawPointer) {
    lastSize = view.bounds.size
  }

  @inline(__always) func applied(_ view: SessionView, _ session: UnsafeMutableRawPointer, _ revision: Revision) {}

  mutating func resize(_ view: SessionView, _ session: UnsafeMutableRawPointer) -> Int32 {
    let size = view.bounds.size
    guard size.width > 0, size.height > 0, size != lastSize else { return 0 }
    guard exact_session_resize(session, Float(size.width), Float(size.height), Float(NSFont.systemFontSize)) else { return -1 }
    lastSize = size
    return 1
  }
}
"#,
        );
    }
    emit_host_init_and_window_links(selected, swift);
    if selected.choice_states || selected.collects_menu_rows() {
        swift.push_str(&format!(
            "let macChoiceMask: UInt32 = {}\n",
            exact_scene::state::CHECKED
                | exact_scene::state::PRESSED
                | exact_scene::state::SELECTED
        ));
    }
    if selected.choice_states {
        swift.push_str(include_str!("../swift/Choices.swift"));
    } else {
        swift.push_str(r#"typealias MacChoiceBox = SceneBoxView
@inline(__always) func syncMacChoice(_ view: SceneControlView, _ snapshot: Snapshot) {}
@inline(__always) func paintMacChoice(_ view: SceneControlView, _ layer: CALayer, _ pressed: Bool) {}
"#);
    }
    if selected.tab_indices {
        swift.push_str(
            r#"let macHasTabRanks = true
func macTabRank(_ snapshot: Snapshot, _ id: UInt32) -> Int64? {
  guard let row: ExactSceneKeyboardHints = snapshot.row(id, .keyboardhints), row.flags & 1 != 0 else { return nil }
  return row.rank
}
func macTabRanksChanged(_ revision: Revision) -> Bool {
  !revision.keyboard_hints.isEmpty || revision.removals.contains { $0.table == SceneTable.keyboardhints.rawValue }
}
"#,
        );
    } else {
        swift.push_str(
            r#"let macHasTabRanks = false
@inline(__always) func macTabRank(_ snapshot: Snapshot, _ id: UInt32) -> Int64? { nil }
@inline(__always) func macTabRanksChanged(_ revision: Revision) -> Bool { false }
"#,
        );
    }
    if selected.retain_focus {
        swift.push_str(
            r#"func macRetainsFocus(_ snapshot: Snapshot, _ id: UInt32) -> Bool {
  var node: UInt32? = id
  while let at = node {
    if let row: ExactSceneKeyboardHints = snapshot.row(at, .keyboardhints), row.flags & 2 != 0 { return true }
    node = UInt32(exactly: snapshot.parent(at))
  }
  return false
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func macRetainsFocus(_ snapshot: Snapshot, _ id: UInt32) -> Bool { false }\n",
        );
    }
    if selected.return_presses {
        swift.push_str(
            r#"func macReturnPresses(_ control: SceneControlView) -> Bool {
  guard let snapshot = control.enclosingSessionView()?.snapshot else { return false }
  var node = control.nodeId
  while let parent = UInt32(exactly: snapshot.parent(node)) {
    if let row: ExactSceneKeyboardHints = snapshot.row(parent, .keyboardhints), row.flags >> 2 != 0 {
      return row.flags >> 2 == 2
    }
    node = parent
  }
  return false
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func macReturnPresses(_ control: SceneControlView) -> Bool { false }\n",
        );
    }
    if selected.tooltips {
        swift.push_str(
            r#"func macHasTitle(_ snapshot: Snapshot, _ id: UInt32) -> Bool {
  exact_snapshot_row(snapshot.raw, SceneTable.advisorytitle.rawValue, UInt64(id)) != nil
}
func macAdvisoryTitle(_ snapshot: Snapshot, _ id: UInt32) -> String? {
  let text = stringBytes {
    exact_snapshot_side_text(snapshot.raw, SceneTable.advisorytitle.rawValue, UInt64(id), $0)
  }
  return text.isEmpty ? nil : text
}
@MainActor func applyMacTitle(_ view: NSView, _ snapshot: Snapshot, _ id: UInt32) {
  let help = macAdvisoryTitle(snapshot, id)
  if view.toolTip != help {
    view.toolTip = help
    view.setAccessibilityHelp(help)
  }
}
"#,
        );
    } else {
        swift.push_str(
            r#"@inline(__always) func macHasTitle(_ snapshot: Snapshot, _ id: UInt32) -> Bool { false }
@inline(__always) func macAdvisoryTitle(_ snapshot: Snapshot, _ id: UInt32) -> String? { nil }
@inline(__always) func applyMacTitle(_ view: NSView, _ snapshot: Snapshot, _ id: UInt32) {}
"#,
        );
    }
    if selected.segmented_controls() {
        swift.push_str(&format!(
            r#"let macSelectedMask: UInt32 = {}
let macCheckedMask: UInt32 = {}
func macTabContainer(_ snapshot: Snapshot, _ id: UInt32) -> Bool {{
  let role = snapshot.role(id)
  return ({} && role == .tablist) || ({} && role == .radiogroup)
}}
"#,
            exact_scene::state::SELECTED,
            exact_scene::state::CHECKED,
            selected.tab_strips,
            selected.radio_strips,
        ));
        swift.push_str(
            r#"@MainActor func syncMacTabs(_ host: SessionView, _ snapshot: Snapshot, _ ids: [UInt32]) {
  MacTabStrip.sync(host, snapshot, ids)
}
@MainActor func macTabKeyView(_ view: NSView?) -> NSView? {
  MacTabStrip.inGroup(view)
}
@MainActor func macTabFocusNode(_ view: NSView) -> UInt32? {
  (view as? MacTabStrip)?.selectedNode
}
"#,
        );
    } else {
        swift.push_str(r#"@inline(__always) func macTabContainer(_ snapshot: Snapshot, _ id: UInt32) -> Bool { false }
@inline(__always) func syncMacTabs(_ host: SessionView, _ snapshot: Snapshot, _ ids: [UInt32]) {}
@inline(__always) func macTabKeyView(_ view: NSView?) -> NSView? { nil }
@inline(__always) func macTabFocusNode(_ view: NSView) -> UInt32? { nil }
"#);
    }
    emit_scroll_and_recycle_links(selected, swift);
    if selected.hover {
        let scrolling = if selected.scroll {
            "if let scroll = view as? SceneScrollView, scroll.isLiveScrolling { return nil }"
        } else {
            ""
        };
        swift.push_str(&format!(
            r#"func appHoverTarget(_ hit: NSView?, _ host: SessionView) -> UInt32? {{
  var candidate = hit
  var target: UInt32?
  while let view = candidate, view !== host {{
    {scrolling}
    if target == nil, let box = view as? SceneBoxView, box.listensHover,
      !box.isDisabled, !box.pointerEventsNone {{
      target = box.nodeId
    }}
    candidate = view.superview
  }}
  return target
}}
"#
        ));
    } else {
        swift.push_str("@inline(__always) func appHoverTarget(_ hit: NSView?, _ host: SessionView) -> UInt32? { nil }\n");
    }
    emit_router_and_href_links(selected, header, swift);
    emit_dialog_and_menu_links(selected, swift);
    emit_chrome_material_and_scope_links(selected, swift);
}

fn emit_host_init_and_window_links(selected: &SelectedPlan, swift: &mut String) {
    let mut init_body = String::new();
    if selected.workspace {
        swift.push_str(&format!(
            "let macTableSelectionMask: UInt32 = {}\n",
            exact_scene::state::SELECTED | exact_scene::state::PRESSED
        ));
        init_body.push_str("  host.workspaceStorage = MacWorkspace(host: host)\n");
        swift.push_str(
            r#"@MainActor func installMacDocumentCommands() { ExactTextDocument.installCommands() }
@MainActor func installMacWorkspace(_ window: ExactWindow, _ host: SessionView) {
  (host.workspaceStorage as? MacWorkspace)?.install(in: window)
}
@MainActor func syncMacWorkspace(_ host: SessionView, _ snapshot: Snapshot, _ whole: Bool, _ changed: Set<UInt32>, _ removed: [UInt32], _ revision: Revision) {
  (host.workspaceStorage as? MacWorkspace)?.sync(snapshot, whole: whole, changed: changed, removed: removed, revision: revision)
}
@MainActor func workspaceKeyView(_ host: SessionView, _ id: UInt32) -> NSView? {
  (host.workspaceStorage as? MacWorkspace)?.keyView(id) ?? (host.views[id] as? SceneTextAreaScroll)?.textArea
}
@MainActor func canCloseMacWorkspace(_ window: ExactWindow) -> Bool {
  (window.sessionView?.workspaceStorage as? MacWorkspace)?.windowShouldClose(window) ?? true
}
@MainActor func reviewMacQuit() -> NSApplication.TerminateReply {
  MacWorkspace.review(windows: NSApp.windows.compactMap { $0 as? ExactWindow }) {
    NSApp.reply(toApplicationShouldTerminate: $0)
  }
}
"#,
        );
    } else {
        let body = if selected.field {
            "(host.views[id] as? SceneTextAreaScroll)?.textArea"
        } else {
            "nil"
        };
        swift.push_str(&format!("@inline(__always) func workspaceKeyView(_ host: SessionView, _ id: UInt32) -> NSView? {{ {body} }}\n"));
        swift.push_str(
            r#"@inline(__always) func installMacDocumentCommands() {}
@inline(__always) func installMacWorkspace(_ window: ExactWindow, _ host: SessionView) {}
@inline(__always) func syncMacWorkspace(_ host: SessionView, _ snapshot: Snapshot, _ whole: Bool, _ changed: Set<UInt32>, _ removed: [UInt32], _ revision: Revision) {}
@inline(__always) func canCloseMacWorkspace(_ window: ExactWindow) -> Bool { true }
@inline(__always) func reviewMacQuit() -> NSApplication.TerminateReply { .terminateNow }
"#,
        );
    }
    if selected.dialogs || selected.menus || selected.shortcuts || selected.context_menus {
        init_body.push_str("  let mh = MacMenuHost(); mh.host = host; host.menuHostStorage = mh\n");
    }
    if selected.dialogs {
        init_body
            .push_str("  let dh = MacDialogHost(); dh.host = host; host.dialogHostStorage = dh\n");
    }
    if !selected.field {
        swift.push_str(
            r#"@inline(__always) func addMacPlainPaste(to menu: NSMenu) {}
@inline(__always) func macWorkspaceComposing(_ host: SessionView) -> Bool { false }
@inline(__always) func finishAppFieldComposition(_ host: SessionView) -> Bool { false }
@inline(__always) func prepareAppFieldPress(_ host: SessionView, _ valid: () -> Bool) -> Bool { true }
"#,
        );
    }
    if selected.field {
        init_body.push_str(
            "  let dd = MacDragDropHost(); dd.host = host; dd.register(on: host); host.dragDropHostStorage = dd\n",
        );
    }
    if selected.local_drops {
        init_body.push_str("  host.registerForDraggedTypes([.string, .html, .fileURL])\n");
        swift.push_str(include_str!("../../../apple/swift/LocalDrop.swift"));
        swift.push_str(include_str!("../swift/DropLinks.swift"));
    } else {
        swift.push_str(
            "@inline(__always) func isLocalDropHit(_ box: SceneBoxView) -> Bool { false }\n",
        );
        swift.push_str("extension SessionView { @inline(__always) func exitLocalDrag(_ sender: NSDraggingInfo?) {} }\n");
        swift.push_str("extension SessionView { @inline(__always) func localLinkDrop(_ sender: NSDraggingInfo, commit: Bool) -> Bool? { nil } }\n");
    }
    if init_body.is_empty() {
        swift.push_str("@inline(__always) func initMacOptionalHosts(_ host: SessionView) {}\n");
    } else {
        swift.push_str(&format!(
            "@MainActor func initMacOptionalHosts(_ host: SessionView) {{\n{init_body}}}\n"
        ));
    }

    if selected.field {
        swift.push_str(
            r#"@MainActor func validateAppDrag(_ host: SessionView, _ sender: NSDraggingInfo) -> NSDragOperation {
  (host.dragDropHostStorage as? MacDragDropHost)?.validateDrag(sender, in: host) ?? []
}
@MainActor func performAppDrop(_ host: SessionView, _ sender: NSDraggingInfo) -> Bool {
  (host.dragDropHostStorage as? MacDragDropHost)?.performDrop(sender, in: host) ?? false
}
"#,
        );
    } else {
        swift.push_str(
            r#"@inline(__always) func validateAppDrag(_ host: SessionView, _ sender: NSDraggingInfo) -> NSDragOperation { [] }
@inline(__always) func performAppDrop(_ host: SessionView, _ sender: NSDraggingInfo) -> Bool { false }
"#,
        );
    }
}

fn emit_scroll_and_recycle_links(selected: &SelectedPlan, swift: &mut String) {
    if selected.worker_engine {
        swift.push_str(
            r#"@MainActor func appRowImage(_ view: NSView, _ label: MacLabel, _ ink: CGColor, _ scale: CGFloat, _ space: CGColorSpace, _ draw: () -> CGImage?) -> CGImage? {
  guard label.text.utf8.count <= 64, let list = view.enclosingScrollView as? SceneScrollView else { return draw() }
  let images = list.rowImages ?? MacRowImages()
  if list.rowImages == nil { list.rowImages = images }
  return images.image(
    label, ink, view.bounds.size, scale, space,
    inlineDark: label.runs.joined != nil && macViewIsDark(view),
    admitLarge: list.isLiveScrolling
      || list.contentView.bounds.intersects(view.convert(view.bounds, to: list.contentView)), draw)
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func appRowImage(_ view: NSView, _ label: MacLabel, _ ink: CGColor, _ scale: CGFloat, _ space: CGColorSpace, _ draw: () -> CGImage?) -> CGImage? { draw() }\n",
        );
    }
    if selected.grouped_rows {
        let metric = exact_schema::metrics::named("-exact-grouped-separator-end").unwrap();
        let exact_schema::MetricValue::Number(end) = metric.macos else {
            panic!("the Mac separator inset must resolve to points")
        };
        swift.push_str(&format!("let macGroupedLineInset: CGFloat = {end}\n"));
        swift.push_str(include_str!("../swift/GroupedLines.swift"));
    } else {
        swift.push_str(
            r#"struct MacGroupedLines {
  var shape: CAShapeLayer? { nil }
  @inline(__always) func clear() {}
  @inline(__always) func paint(_ layer: CALayer, _ fill: CALayer?, _ dark: Bool) {}
}
@inline(__always) func applyMacGroupedLines(_ host: SessionView, _ snapshot: Snapshot, _ ids: [UInt32], _ grid: PixelGrid) {}
"#,
        );
    }
    if selected.pinned_headers {
        swift.push_str(include_str!("../swift/SectionHeaders.swift"));
    } else {
        swift.push_str(
            r#"struct MacHeaderFace: Equatable {
  static func pins(_ node: ExactSceneNode) -> Bool { false }
  var pinned: Bool { false }
  func ground(_ dark: Bool) -> CGColor? { nil }
}
struct MacSectionHeaders {
  func position(_ list: NSScrollView) {}
}
@inline(__always) func applyMacSectionHeaders(_ host: SessionView, _ snapshot: Snapshot, _ ids: [UInt32], _ grid: PixelGrid, changed: Set<UInt32>?) {}
"#,
        );
    }
    if selected.scroll && selected.reveal {
        swift.push_str(include_str!("../swift/Reveal.swift"));
    } else {
        swift.push_str("struct MacReveal { @inline(__always) func apply(_ host: SessionView, _ id: UInt32, _ kind: UInt32) {} }
");
    }
    if selected.scroll {
        swift.push_str(
            r#"func isMacScrollView(_ view: NSView) -> Bool { view is SceneScrollView }
@MainActor func appDefersRestingPointer(_ hit: NSView?) -> Bool {
  (hit?.enclosingScrollView as? SceneScrollView)?.isLiveScrolling == true
}
func makeMacScrollView(_ id: UInt32, host: SessionView) -> NSView {
  let s = SceneScrollView(nodeId: id, frame: .zero)
  s.host = host
  return s
}
func macScrollDocumentContainer(_ view: NSView) -> NSView? {
  (view as? SceneScrollView)?.flippedDoc
}
func macScrollDocumentNode(_ view: NSView) -> UInt32? {
  (view as? FlippedDocumentView)?.scrollOwner?.nodeId
}
@MainActor func deferAppScrollOrder(_ parent: NSView, _ desired: [NSView]) -> Bool {
  macCoreOffMain && (parent as? FlippedDocumentView)?.deferOrder(desired) == true
}
@MainActor func revisitAppScrollOrder(_ host: SessionView, _ parents: inout [ObjectIdentifier: NSView]) {
  (host.scrollReportsStorage as? MacScrollReports)?.revisitOrder(&parents)
}
func configureMacScrollView(_ view: NSView, _ id: UInt32, _ snapshot: Snapshot, _ host: SessionView, _ testId: String?, _ axHidden: Bool) -> Bool {
  guard let scroll = view as? SceneScrollView else { return false }
  scroll.host = host
  let extent: ExactSceneScrollExtent? = snapshot.row(id, .scrollextent)
  scroll.reportAxis = extent?.report_axis ?? 0
"#,
        );
        if selected.scroll_policy {
            swift.push_str(
                r#"  let policy: ExactSceneScrollPolicy? = snapshot.row(id, .scrollpolicy)
  scroll.setScrollPolicy(policy.map { row in
    MacScrollPolicy(
      manual: row.mode == 4, automaticIndicators: row.indicators != 2,
      content: NSEdgeInsets(
        top: CGFloat(row.content_top), left: CGFloat(row.content_left),
        bottom: CGFloat(row.content_bottom), right: CGFloat(row.content_right)),
      track: NSEdgeInsets(
        top: CGFloat(row.vertical_top), left: CGFloat(row.horizontal_left),
        bottom: CGFloat(row.vertical_bottom), right: CGFloat(row.horizontal_right)))
  }, placing: true)
"#,
            );
        }
        swift.push_str(
            r#"  if macosHasScrollIndicators, let node = snapshot.node(id) {
    scroll.setIndicators(
      hidden: node.flags & SceneFlag.scrollbarHidden != 0,
      thin: node.flags & SceneFlag.scrollbarThin != 0)
  }
  if macosHasSnap, let snap = snapshotSnapPortRow(snapshot, id) {
    scroll.snapAxis = snap.axes
  } else {
    scroll.snapAxis = 0
  }
  if let paint: ExactScenePaint = snapshot.row(id, .paint) {
    let r = CGFloat(paint.top_left_x)
    scroll.applyRoundedClip(
      radius: r,
      border: NSEdgeInsets(
        top: CGFloat(paint.top), left: CGFloat(paint.left),
        bottom: CGFloat(paint.bottom), right: CGFloat(paint.right)))
  } else {
    scroll.applyRoundedClip(radius: 0, border: NSEdgeInsets())
  }
  // A content-derived name could visit every mounted row on each scroll.
  let label: ExactSceneLabel? = snapshot.row(id, .label)
  scroll.syncAccessibility(label: label == nil ? "" : snapshot.name(id), identifier: testId ?? "", hidden: axHidden)
  return true
}
func resetRecycledMacScroll(_ view: NSView, oldId: UInt32, newId: UInt32, host: SessionView) {
  (view as? SceneScrollView)?.resetForRecycle(oldId: oldId, newId: newId, host: host)
}
func forwardBoxWheelToScrollOwner(_ box: NSView, _ event: NSEvent) -> Bool {
  var cur: NSView? = box.superview
  while let v = cur {
    if let doc = v as? FlippedDocumentView, let scroller = doc.scrollOwner {
      scroller.scrollWheel(with: event)
      return true
    }
    cur = v.superview
  }
  return false
}
func cancelAppScrollReports(_ host: SessionView) {
  (host.scrollReportsStorage as? MacScrollReports)?.cancel()
}
func appScrollQuietHits(_ host: SessionView) -> Int {
  (host.scrollReportsStorage as? MacScrollReports)?.quietHitCount ?? 0
}
func appScrollPostedCount(_ host: SessionView) -> Int {
  (host.scrollReportsStorage as? MacScrollReports)?.postedCount ?? 0
}
func scriptAppScroll(_ host: SessionView, _ id: UInt32, _ offset: Double) -> Bool {
  guard let scroll = host.views[id] as? SceneScrollView else { return false }
  scroll.isLiveScrolling = true
  let axis = scroll.mainAxis()
  let clamped = max(0, min(axis.maximum, offset))
  let pt = axis.across ? NSPoint(x: clamped, y: 0) : NSPoint(x: 0, y: clamped)
  scroll.contentView.scrollToPosition(pt)
  scroll.reflectScrolledClipView(scroll.contentView)
  host.enqueueMacScroll(scroll, allowQuiet: true, interactive: true)
  host.flushMacScrollReports()
  return true
}
func scriptAppScrollSettle(_ host: SessionView, _ id: UInt32) -> Bool {
  guard let scroll = host.views[id] as? SceneScrollView else { return false }
  scroll.finishScrollSettle()
  return true
}
func prepareAppRowRecycle(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, _ removed: [UInt32]) -> MacRowRecyclePlan {
  host.prepareMacRowRecycle(snapshot, revision, removed)
}
func appRowRecycleContainsOld(_ plan: MacRowRecyclePlan, _ id: UInt32) -> Bool {
  plan.contains { $0.old == id }
}
func detachAppRecycledViews(_ host: SessionView, _ plan: MacRowRecyclePlan) -> MacRecycledViews {
  host.detachMacRecycledViews(plan)
}
func adoptAppRecycledViews(_ host: SessionView, _ detached: MacRecycledViews) {
  host.adoptMacRecycledViews(detached)
}
"#,
        );
    } else {
        swift.push_str(
            r#"@inline(__always) func isMacScrollView(_ view: NSView) -> Bool { false }
@inline(__always) func appDefersRestingPointer(_ hit: NSView?) -> Bool { false }
@inline(__always) func makeMacScrollView(_ id: UInt32, host: SessionView) -> NSView { SceneBoxView(nodeId: id, frame: .zero) }
@inline(__always) func macScrollDocumentContainer(_ view: NSView) -> NSView? { nil }
@inline(__always) func macScrollDocumentNode(_ view: NSView) -> UInt32? { nil }
@inline(__always) func deferAppScrollOrder(_ parent: NSView, _ desired: [NSView]) -> Bool { false }
@inline(__always) func revisitAppScrollOrder(_ host: SessionView, _ parents: inout [ObjectIdentifier: NSView]) {}
@inline(__always) func updateAppScrollExtent(
  _ view: NSView, _ extent: @autoclosure () -> CGSize, revision: Revision? = nil,
  paneSize: CGSize? = nil, extentDirty: Bool? = nil, place: () -> Void = {}
) { place() }
@inline(__always) func configureMacScrollView(_ view: NSView, _ id: UInt32, _ snapshot: Snapshot, _ host: SessionView, _ testId: String?, _ axHidden: Bool) -> Bool { false }
@inline(__always) func resetRecycledMacScroll(_ view: NSView, oldId: UInt32, newId: UInt32, host: SessionView) {}
@inline(__always) func forwardBoxWheelToScrollOwner(_ box: NSView, _ event: NSEvent) -> Bool { false }
@discardableResult @inline(__always) func flushAppScrollReports(_ host: SessionView, beforeDrop: Bool = false) -> Bool { true }
@inline(__always) func cancelAppScrollReports(_ host: SessionView) {}
@inline(__always) func appScrollQuietHits(_ host: SessionView) -> Int { 0 }
@inline(__always) func appScrollPostedCount(_ host: SessionView) -> Int { 0 }
@inline(__always) func scriptAppScroll(_ host: SessionView, _ id: UInt32, _ y: Double) -> Bool { false }
@inline(__always) func scriptAppScrollSettle(_ host: SessionView, _ id: UInt32) -> Bool { false }
@inline(__always) func prepareAppRowRecycle(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, _ removed: [UInt32]) -> Int { 0 }
@inline(__always) func appRowRecycleContainsOld(_ plan: Int, _ id: UInt32) -> Bool { false }
@inline(__always) func detachAppRecycledViews(_ host: SessionView, _ plan: Int) -> Int { 0 }
@inline(__always) func adoptAppRecycledViews(_ host: SessionView, _ detached: Int) {}
"#,
        );
    }
}

fn emit_router_and_href_links(selected: &SelectedPlan, header: &mut String, swift: &mut String) {
    if selected.router && selected.dialogs && selected.native_hints {
        swift.push_str(
            r#"@MainActor func waitingForDialog(_ host: SessionView) -> Bool {
  guard let dialogs = host.dialogHostStorage as? MacDialogHost else { return false }
  return dialogs.transitions.waitForDismissal { [weak host] in
    if let host { host.routeSheets.settle(host) }
  }
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func waitingForDialog(_ host: SessionView) -> Bool { false }\n",
        );
    }
    if selected.route_sheets && selected.captured.is_some() && !selected.origin {
        crate::links_desktop::emit_route_owners(selected, header, swift);
        swift.push_str(include_str!("../swift/RouteSheets.swift"));
        if selected.field || selected.local_drops {
            swift.push_str(include_str!("../swift/SheetDrops.swift"));
        }
        if !(selected.nav_chrome && selected.native_hints) {
            swift.push_str("@inline(__always) func syncRouteToolbars(_ host: SessionView, _ snapshot: Snapshot) {}\n");
        }
    } else {
        swift.push_str(
            r#"struct AppRouteSheets {
  @inline(__always) var front: NSWindow? { nil }
  @inline(__always) var toolbar: AnyObject? { nil }
  @inline(__always) func prepare(_ groups: [[ExactSceneEntry]]) -> UInt32? { nil }
  @inline(__always) var transitioning: Bool { false }
  @inline(__always) var probePending: Bool { false }
  @inline(__always) func deferTake() -> Bool { false }
  @MainActor @inline(__always) func settle(_ host: SessionView) { host.routeRoots.restoreFocus(host) }
  @inline(__always) func changedChrome() {}
  @inline(__always) func retry(_ host: SessionView) {}
  @inline(__always) func fitChanged() {}
  @inline(__always) func retire() {}
}
struct AppRouteOwners {
  @inline(__always) var hasMounts: Bool { false }
  @inline(__always) func pane(_ id: UInt32, _ generation: UInt32) -> NSView? { nil }
  @inline(__always) func localOrigin(_ id: UInt32, _ generation: UInt32, _ origin: CGPoint) -> CGPoint { .zero }
  @inline(__always) func retainMounted(_ snapshot: Snapshot) {}
  @inline(__always) func retry(_ host: SessionView) {}
}
"#,
        );
    }
    if !selected.router {
        swift.push_str(
            r#"struct AppRouteRoots {
  @inline(__always) func restoreFocus(_ host: SessionView) {}
  var toolbarRoutes: Set<UInt32> { [] }
  var showBack: Bool { false }
  var backRoute: UInt32? { nil }
  @inline(__always) func contains(_ node: UInt32) -> Bool { false }
  @inline(__always) func update(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision) -> Set<UInt32> { [] }
}
extension SessionView {
  @inline(__always) func syncEntryVisibility(in snapshot: Snapshot) {}
  @inline(__always) func performNavigationBack() -> Bool { false }
}
"#,
        );
    }

    if selected.drag_links && selected.hrefs && selected.native_hints {
        swift.push_str(include_str!("../../../apple/swift/LinkOffer.swift"));
        swift.push_str(include_str!("../swift/DragLinks.swift"));
    } else {
        swift.push_str(
            "@inline(__always) func bindDragLink(_ view: SceneControlView, _ node: ExactSceneNode?, _ snapshot: Snapshot?) {}\n",
        );
    }
    if selected.spring_links && selected.hrefs && selected.native_hints {
        swift.push_str(include_str!("../swift/SpringLinks.swift"));
    } else {
        swift.push_str(
            "typealias AppSceneControl = SceneControlView\n\
             @inline(__always) func bindSpringLink(_ view: SceneControlView, _ node: ExactSceneNode, _ snapshot: Snapshot) {}\n",
        );
    }
    let hrefs = selected.hrefs && selected.native_hints;
    if hrefs || selected.open_url {
        swift.push_str(
            &r#"struct AppExternalLinks {
  var open: (URL) -> Bool = { NSWorkspace.shared.open($0) }

  static func destination(_ text: String) -> URL? {
    guard !text.unicodeScalars.contains(where: { $0.properties.generalCategory == .control }),
      let url = URL(string: text), let scheme = url.scheme?.lowercased(),
      ["$schemes"].contains(scheme)
    else { return nil }
    return url
  }
}
"#
            .replace(
                "$schemes",
                &allowed_schemes(UrlSink::Href, &[]).join(r#"", ""#),
            ),
        );
    } else {
        swift.push_str("struct AppExternalLinks {}\n");
    }
    if selected.selection_range {
        swift.push_str(include_str!("../swift/FieldRangeAppKit.swift"));
    } else {
        swift.push_str("struct FieldRangeCommands { @inline(__always) func consume(_ host: SessionView, _ kind: UInt32, _ arg: UInt32) -> Bool { false } }\n");
    }
    if selected.open_url {
        swift.push_str(include_str!("../swift/OpenURL.swift"));
    } else {
        swift.push_str("struct MacURLCommand { @MainActor @inline(__always) mutating func consume(_ host: SessionView, _ kind: UInt32, _ arg: UInt32) -> Bool { false } }\n");
    }
    if hrefs {
        swift.push_str(
            r#"private func appHrefValue(_ snapshot: Snapshot, _ id: UInt32) -> String {
  stringBytes { exact_snapshot_side_text(snapshot.raw, SceneTable.href.rawValue, UInt64(id), $0) }
}
private func appExternalURL(_ snapshot: Snapshot, _ id: UInt32) -> URL? {
  AppExternalLinks.destination(appHrefValue(snapshot, id))
}
extension SceneControlView {
  override func accessibilityURL() -> URL? {
    guard axRole == .link, !axHidden, let host = enclosingSessionView(), !host.retired,
      host.views[nodeId] === self, let snapshot = host.snapshot,
      let row: ExactSceneHref = snapshot.row(nodeId, .href), row.external != 0
    else { return nil }
    return appExternalURL(snapshot, nodeId)
  }
}
func followAppHref(_ host: SessionView, _ id: UInt32, _ snapshot: Snapshot) -> Bool {
  guard let row: ExactSceneHref = snapshot.row(id, .href), let session = host.session,
    let node = snapshot.node(id)
  else { return false }
  if row.external == 0 {
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: id, generation: node.generation)
    // Native event wire: navigate = 3.
    if postAppNativeEvent(session, target, 3, appHrefValue(snapshot, id), snapshot) {
      host.take()
    }
    return true
  }
  if let url = appExternalURL(snapshot, id) {
    _ = host.externalLinks.open(url)
  }
  return true
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func followAppHref(_ host: SessionView, _ id: UInt32, _ snapshot: Snapshot) -> Bool { false }\n",
        );
    }
}

pub(crate) fn emit_worker_dialogs(header: &mut String, swift: &mut String) {
    header.push_str(
        r#"int32_t exact_worker_set_presented_dialogs(void *, const uint32_t *, size_t);
"#,
    );
    swift.push_str(include_str!("../swift/WorkerDialogs.swift"));
}

fn emit_dialog_and_menu_links(selected: &SelectedPlan, swift: &mut String) {
    if selected.status_items {
        swift.push_str(include_str!("../swift/StatusItems.swift"));
        if selected.archive_plan.images {
            swift.push_str(include_str!("../swift/StatusImages.swift"));
        } else {
            swift.push_str(
                "@inline(__always) func macStatusImage(_ host: SessionView, _ snapshot: Snapshot, _ id: UInt32) -> NSImage? { nil }\n",
            );
        }
    } else {
        swift.push_str(
            r#"@inline(__always) func hasMacStatusItems(_ host: SessionView) -> Bool { false }
@inline(__always) func macStatusButton(_ host: SessionView, _ id: UInt32) -> NSStatusBarButton? { nil }
@inline(__always) func retireMacStatusItems(_ host: SessionView) {}
"#,
        );
    }
    if (selected.dialogs || selected.menus || selected.shortcuts || selected.context_menus)
        && selected.native_hints
    {
        if selected.dock {
            swift.push_str(include_str!("../swift/Dock.swift"));
        } else {
            swift.push_str(
                r#"@inline(__always) func activateMacDock(_ controller: MacMainMenuController, _ owner: MacMenuHost) {}
"#,
            );
        }
        swift.push_str(
            r#"@MainActor func activateAppWindowMenus(_ host: SessionView) {
  guard let menuHost = host.menuHostStorage as? MacMenuHost,
    let delegate = NSApp?.delegate as? ExactMacAppDelegate
  else { return }
  let controller =
    (delegate.mainMenuControllerStorage as? MacMainMenuController)
    ?? {
      let c = MacMainMenuController()
      delegate.mainMenuControllerStorage = c
      return c
    }()
  controller.activate(menuHost)
}
@MainActor func syncAppEditorKeys(_ window: ExactWindow) {
  guard let host = window.sessionView, host.isWindowKey else { return }
  (host.menuHostStorage as? MacMenuHost)?.syncEditorKeys()
}
@MainActor func deactivateAppWindowMenus(_ host: SessionView) {
  guard let menuHost = host.menuHostStorage as? MacMenuHost,
    let delegate = NSApp?.delegate as? ExactMacAppDelegate,
    let controller = delegate.mainMenuControllerStorage as? MacMainMenuController
  else { return }
  controller.deactivate(menuHost)
}
private func decodeLenPrefixed3(_ raw: String) -> (String, String, String) {
  let bytes = Array(raw.utf8)
  var pos = 0
  func nextPart() -> String {
    var colon = pos
    while colon < bytes.count && bytes[colon] != 58 { colon += 1 }
    guard colon < bytes.count,
      let len = Int(String(decoding: bytes[pos..<colon], as: UTF8.self)),
      colon + 1 + len <= bytes.count
    else { return "" }
    let start = colon + 1
    pos = start + len
    return String(decoding: bytes[start..<pos], as: UTF8.self)
  }
  return (nextPart(), nextPart(), nextPart())
}
@MainActor func syncAppMenuCommands(
  _ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, whole: Bool,
  changed: Set<UInt32>, removed: [UInt32], reordered: Bool
) {
  guard let menuHost = host.menuHostStorage as? MacMenuHost else { return }
  var candidates = Set(revision.menu_commands.map(\.node))
  candidates.formUnion(revision.shortcuts.map(\.node))
  var refresh = !revision.entries.isEmpty || !revision.dialogs.isEmpty
  for removal in revision.removals {
    switch removal.table {
    case SceneTable.menucommand.rawValue, SceneTable.shortcut.rawValue:
      candidates.insert(UInt32(truncatingIfNeeded: removal.key))
    case SceneTable.entry.rawValue, SceneTable.dialog.rawValue: refresh = true
    default: break
    }
  }
  let updated = menuHost.commands.update(
    whole: whole, candidates: candidates, changed: changed, removed: removed, reordered: reordered,
    refreshAll: refresh, roots: revision.children.prefix(Int(revision.header.roots)),
    parent: { snapshot.parent($0) }, children: snapshot.children
  ) { id in
    let menu: ExactSceneMenuCommand? = snapshot.row(id, .menucommand)
    let shortcut: ExactSceneShortcut? = snapshot.row(id, .shortcut)
    guard menu != nil || shortcut != nil, let node = snapshot.node(id) else { return nil }
    let enabled = (node.flags & SceneFlag.disabled) == 0 && !snapshot.inert(id)
      && ((menu?.flags ?? 0) & 1) == 0 && host.hasCommandLayout(node, in: snapshot)
    let spec = menu.map { _ in
      decodeLenPrefixed3(stringBytes {
        exact_snapshot_side_text(snapshot.raw, SceneTable.menucommand.rawValue, UInt64(id), $0)
      })
    }
    let keys = shortcut.map { _ in
      stringBytes {
        exact_snapshot_side_text(snapshot.raw, SceneTable.shortcut.rawValue, UInt64(id), $0)
      }
    } ?? spec?.1 ?? ""
    let chords = keys.split(whereSeparator: \.isWhitespace).compactMap { MacKeyChord.parse(String($0)) }
    var item: MacProjectedMenuItem?
    if let menu, let (placement, _, title) = spec, let destination = macMenuPlacement(placement) {
      let label = title.isEmpty ? snapshot.name(id) : title
      item = MacProjectedMenuItem(
        menuTitle: destination.title, title: label.isEmpty ? "Command" : label, nodeId: id,
        generation: node.generation, chord: chords.first, enabled: enabled,
        checked: (menu.flags & 2) != 0, startsSection: destination.startsSection,
        toolTip: macAdvisoryTitle(snapshot, id), inDock: destination.dock)
    } else if (spec?.0 ?? "").isEmpty && chords.contains(.settings) {
      item = MacProjectedMenuItem(
        menuTitle: "", title: "Settings…", nodeId: id,
        generation: node.generation, chord: .settings,
        enabled: enabled, checked: false, startsSection: true,
        toolTip: macAdvisoryTitle(snapshot, id), isDefaultSettings: true)
    }
    return MacMenuHost.Command(nodeId: id, item: item, chords: enabled ? chords : [])
  }
  if updated { menuHost.publishCommands() }
"#,
        );
        if selected.status_items {
            swift.push_str(
                "  syncMacStatusItems(menuHost, host, snapshot, updated || whole || reordered || refresh, changed, removed)\n",
            );
        }
        swift.push_str("}\n");
    } else {
        swift.push_str(
            r#"@inline(__always) func activateAppWindowMenus(_ host: SessionView) {}
@inline(__always) func syncAppEditorKeys(_ window: ExactWindow) {}
@inline(__always) func deactivateAppWindowMenus(_ host: SessionView) {}
@inline(__always) func syncAppMenuCommands(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, whole: Bool, changed: Set<UInt32>, removed: [UInt32], reordered: Bool) {}
"#,
        );
    }
    if selected.dialogs && selected.native_hints {
        if selected.material {
            swift.push_str(include_str!("../swift/GlassPanel.swift"));
        } else {
            swift.push_str(
                "@inline(__always) func macGlassPanel(_ dialogs: MacDialogHost, _ id: UInt32, _ snapshot: Snapshot, _ frame: NSRect) -> NSPanel? { nil }\n",
            );
        }
        swift.push_str(
            r#"func appDialogRowsChanged(_ revision: Revision) -> Bool { !revision.dialogs.isEmpty }
func appRemovesDialog(_ row: ExactSceneRemoval) -> Bool { row.table == SceneTable.dialog.rawValue }
func isExternallyHostedAppDialog(_ host: SessionView, _ dialogId: UInt32) -> Bool {
  (host.dialogHostStorage as? MacDialogHost)?.isExternallyHostedDialog(dialogId) ?? false
}
func macInputWindow(_ host: SessionView) -> NSWindow? {
  (host.dialogHostStorage as? MacDialogHost)?.inputWindow ?? host.routeSheets.front ?? host.window
}
func appDialogsPresentedCount(_ host: SessionView) -> Int {
  (host.dialogHostStorage as? MacDialogHost)?.presentedCount ?? 0
}
func appOpenDialogsCount(_ host: SessionView) -> Int {
  (host.dialogHostStorage as? MacDialogHost)?.openDialogIds.count ?? 0
}
func requestCloseAppDialog(_ host: SessionView, _ dialogId: UInt32) {
  (host.dialogHostStorage as? MacDialogHost)?.requestCloseDialog(dialogId)
}
func requestCloseTopmostAppDialog(_ host: SessionView) {
  (host.dialogHostStorage as? MacDialogHost)?.requestCloseTopmost()
}
func isInsideOpenAppDialog(_ host: SessionView, _ nodeId: UInt32, _ snapshot: Snapshot) -> Bool {
  (host.dialogHostStorage as? MacDialogHost)?.containsDescendant(nodeId, in: snapshot) ?? false
}
func syncAppDialogs(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision) {
  (host.dialogHostStorage as? MacDialogHost)?.syncDialogs(in: snapshot, revision: revision)
}
func applyAppDialogCommands(_ host: SessionView, _ commands: [(UInt32, Bool)]) {
  (host.dialogHostStorage as? MacDialogHost)?.applyDialogCommands(commands)
}
func isClosedAppDialog(_ host: SessionView, _ id: UInt32, _ snapshot: Snapshot) -> Bool {
  guard let row: ExactSceneDialog = snapshot.row(id, .dialog), row.commanded != 0 else { return false }
  let open = (host.dialogHostStorage as? MacDialogHost)?.openDialogIds ?? []
  return !open.contains(id)
}
func handleAppDialogPress(_ host: SessionView, _ id: UInt32, _ snapshot: Snapshot, _ mouseValue: String = "") -> Bool {
  guard let dh = host.dialogHostStorage as? MacDialogHost else { return false }
  let inv: ExactSceneInvocation? = snapshot.row(id, .invocation)
  let part: ExactSceneDialogPart? = snapshot.row(id, .dialogpart)
  return dh.handleInvokerOrPart(
    buttonId: id,
    invTarget: inv?.target, invCommand: inv?.command,
    partOwner: part?.owner, partKind: part?.part, mouseValue: mouseValue,
    snapshot: snapshot)
}
func snapshotDialogSpec(_ snapshot: Snapshot, _ id: UInt32) -> MacDialogSpec? {
  guard let row: ExactSceneDialog = snapshot.row(id, .dialog), row.commanded != 0,
    let node = snapshot.node(id)
  else { return nil }
  let (title, detents) = snapshot.dialogAttributes(row)
  var msgParts: [String] = []
  var actions: [MacDialogActionSpec] = []
  for sub in snapshot.subtree([id]) where sub != id {
    guard let sn = snapshot.node(sub) else { continue }
    let part: ExactSceneDialogPart? = snapshot.row(sub, .dialogpart)
    let kind = SceneKind(rawValue: sn.kind) ?? .box
    if part?.part == 2 || (kind == .text && snapshot.parent(sub) == Int64(id)) {
      let t = snapshot.text(sub)
      if !t.isEmpty { msgParts.append(t) }
    } else if part?.part == 4 {
      let label = snapshot.name(sub).isEmpty ? snapshot.text(sub) : snapshot.name(sub)
      let destructive = (part?.style ?? 0) == 2
      let enabled = (sn.flags & SceneFlag.disabled) == 0 && !snapshot.inert(sub)
      actions.append(
        MacDialogActionSpec(
          node: sub, generation: sn.generation, title: label.isEmpty ? "OK" : label, enabled: enabled,
          destructive: destructive))
    }
  }
  return MacDialogSpec(
    kind: row.kind, closedBy: row.closedby, title: title,
    detents: detents,
    message: msgParts.joined(separator: "\n"),
    size: node.frame.size, actions: actions)
}
"#,
        );
        if !selected.worker_engine {
            swift.push_str(
                r#"func queryAppNativeDecisionAllowed(_ session: UnsafeMutableRawPointer, _ reqId: UInt64, _ nodeId: UInt32) -> Bool? {
  var dec = ExactSceneNativeDecision()
  guard exact_session_native_decision(session, &dec), dec.request == reqId, dec.node == nodeId else {
    return true
  }
  return dec.allowed != 0
}
"#,
            );
        }
    } else {
        swift.push_str(
            r#"@inline(__always) func appDialogRowsChanged(_ revision: Revision) -> Bool { false }
@inline(__always) func appRemovesDialog(_ row: ExactSceneRemoval) -> Bool { false }
@inline(__always) func isExternallyHostedAppDialog(_ host: SessionView, _ dialogId: UInt32) -> Bool { false }
@inline(__always) func macInputWindow(_ host: SessionView) -> NSWindow? { host.routeSheets.front ?? host.window }
@inline(__always) func appDialogsPresentedCount(_ host: SessionView) -> Int { 0 }
@inline(__always) func appOpenDialogsCount(_ host: SessionView) -> Int { 0 }
@inline(__always) func requestCloseAppDialog(_ host: SessionView, _ dialogId: UInt32) {}
@inline(__always) func requestCloseTopmostAppDialog(_ host: SessionView) {}
@inline(__always) func isInsideOpenAppDialog(_ host: SessionView, _ nodeId: UInt32, _ snapshot: Snapshot) -> Bool { false }
@inline(__always) func syncAppDialogs(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision) {}
@inline(__always) func applyAppDialogCommands(_ host: SessionView, _ commands: [(UInt32, Bool)]) {}
@inline(__always) func isClosedAppDialog(_ host: SessionView, _ id: UInt32, _ snapshot: Snapshot) -> Bool { false }
@inline(__always) func handleAppDialogPress(_ host: SessionView, _ id: UInt32, _ snapshot: Snapshot, _ mouseValue: String = "") -> Bool { false }
@inline(__always) func queryAppNativeDecisionAllowed(_ session: UnsafeMutableRawPointer, _ reqId: UInt64, _ nodeId: UInt32) -> Bool { true }
"#,
        );
    }
}

fn emit_chrome_material_and_scope_links(selected: &SelectedPlan, swift: &mut String) {
    if selected.nav_chrome && selected.field && selected.worker_engine {
        swift.push_str(
            r#"@MainActor func prepareAppBackEdit(_ host: SessionView) -> Bool {
  guard let toolbar = host.toolbarHostStorage as? MacToolbarHost,
    let snapshot = host.snapshot else { return false }
  // The field that confirmed the edit can lose focus before the worker replies.
  if let pending = toolbar.confirmingField {
    if let node = snapshot.node(pending.id), node.generation == pending.generation,
      !macFieldSettled(host, node) { return false }
    toolbar.confirmingField = nil
  }
  if let id = host.activeFocusedMacNodeId(), let node = snapshot.node(id) {
    guard macFieldSettled(host, node) else { return false }
    if macWorkspaceComposing(host) { toolbar.confirmingField = (id, node.generation) }
  }
  return true
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func prepareAppBackEdit(_ host: SessionView) -> Bool { true }\n",
        );
    }
    let search = selected.header_search && selected.nav_chrome && selected.native_hints;
    if search {
        swift.push_str(include_str!("../swift/ToolbarSearch.swift"));
    } else {
        swift.push_str(
            "@inline(__always) func appSearchField(_ host: SessionView, _ id: UInt32) -> NSTextField? { nil }\n\
             @inline(__always) func focusAppSearchField(_ host: SessionView, _ id: UInt32, _ notifyEngine: Bool) -> Bool? { nil }\n",
        );
    }
    if selected.nav_chrome && selected.native_hints {
        swift.push_str(include_str!("../swift/NavigationCover.swift"));
        if !search {
            swift.push_str(
                "@inline(__always) func macToolbarSearch(_: SessionView, _: Snapshot, _: NSWindow, _: MacToolbarHost, _: Set<UInt32>, _: [MacToolbarHost.Action]) -> NSToolbarItem? { nil }\n",
            );
        }
        if selected.navigation_scroll && !selected.origin {
            swift.push_str(
                r#"private func syncNavigationScroll(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, _ th: MacToolbarHost, whole: Bool) {
  let previous = th.primaryScrolls
  if whole {
    th.primaryScrolls.removeAll(keepingCapacity: true)
  } else {
    for removal in revision.removals where removal.table == SceneTable.chrome.rawValue {
      th.primaryScrolls.removeValue(forKey: UInt32(truncatingIfNeeded: removal.key))
    }
  }
  for row in revision.chrome {
    th.primaryScrolls[row.node] = row.scroll != 0 ? row.scroll : nil
  }
  for (route, id) in previous where th.primaryScrolls[route] != id {
    (host.views[id] as? SceneScrollView)?.setNavigationInsets(primary: false, creditLimit: NSEdgeInsets())
  }
  refreshNavigationInsets(host)
}
func refreshNavigationInsets(_ host: SessionView, route: UInt32? = nil) {
  guard let th = host.toolbarHostStorage as? MacToolbarHost,
    let session = host.session, let snapshot = host.snapshot else { return }
  func refresh(_ id: UInt32) {
    guard let scroll = host.views[id] as? SceneScrollView else { return }
    var measured = ExactNavigationClearance()
    guard exact_session_navigation_clearance(session, snapshot.header.revision, id, &measured) else { return }
    func edges(_ value: ExactSafeAreaInsets) -> NSEdgeInsets {
      NSEdgeInsets(top: CGFloat(value.top), left: CGFloat(value.left),
        bottom: CGFloat(value.bottom), right: CGFloat(value.right))
    }
    scroll.setNavigationInsets(primary: true, creditLimit: edges(measured.credit),
      padding: edges(measured.padding), readsInset: measured.edges != 0)
  }
  if let route {
    if let id = th.primaryScrolls[route] { refresh(id) }
  } else {
    for id in th.primaryScrolls.values { refresh(id) }
  }
}
"#,
            );
        } else {
            swift.push_str("@inline(__always) private func syncNavigationScroll(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, _ th: MacToolbarHost, whole: Bool) {}\n");
        }
        swift.push_str(
            r#"private func decodeMacChromeSpec(_ raw: String) -> (String, String, String) {
  let bytes = Array(raw.utf8)
  var pos = 0
  func readField() -> String {
    var len = 0
    let start = pos
    while pos < bytes.count, bytes[pos] >= 48, bytes[pos] <= 57 {
      len = len &* 10 &+ Int(bytes[pos] - 48)
      pos += 1
    }
    guard pos > start, pos < bytes.count, bytes[pos] == 58 else { return "" }
    pos += 1
    guard len >= 0, pos + len <= bytes.count else { return "" }
    let slice = bytes[pos..<(pos + len)]
    pos += len
    return String(decoding: slice, as: UTF8.self)
  }
  return (readField(), readField(), readField())
}
@MainActor func syncAppToolbarChrome(
  _ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, whole: Bool,
  changed: Set<UInt32>, removed: [UInt32], reordered: Bool
) {
  guard let win = host.window else { return }
  let th: MacToolbarHost
  if let existing = host.toolbarHostStorage as? MacToolbarHost {
    th = existing
  } else {
    th = MacToolbarHost(identifier: "exact.macos.toolbar.\(ObjectIdentifier(host).hashValue)", host: host)
    host.toolbarHostStorage = th
  }
  syncNavigationScroll(host, snapshot, revision, th, whole: whole)
  var candidates = Set(revision.chrome_items.map(\.node))
  var routesChanged = !revision.entries.isEmpty || !revision.chrome.isEmpty
  var modalChanged = !revision.dialogs.isEmpty
  for removal in revision.removals {
    switch removal.table {
    case SceneTable.chrome.rawValue: routesChanged = true
    case SceneTable.chromeitem.rawValue: candidates.insert(UInt32(truncatingIfNeeded: removal.key))
    case SceneTable.entry.rawValue: routesChanged = true
    case SceneTable.dialog.rawValue: modalChanged = true
    default: break
    }
  }
  var fieldChanged = false
  let updated = th.actions.update(
    whole: whole, candidates: candidates, changed: changed, removed: removed, reordered: reordered,
    refreshAll: routesChanged || modalChanged,
    roots: revision.children.prefix(Int(revision.header.roots)),
    parent: { snapshot.parent($0) }, children: snapshot.children
  ) { id in
    guard let row = appToolbarChromeRow(snapshot, id),
      let node = snapshot.node(id) else { return nil }
    if node.kind == SceneKind.field.rawValue {
      fieldChanged = true
      let item = MacToolbarHost.ItemSpec(identifier: "exact.search.\(id).\(node.generation)",
        title: snapshot.name(id), toolTip: nil, symbolName: nil, nodeId: id,
        enabled: snapshot.acceptsTarget(id, generation: node.generation), leading: false)
      return MacToolbarHost.Action(route: row.route, ordinal: row.ordinal, item: item, field: true)
    }
    let raw = stringBytes {
      exact_snapshot_side_text(snapshot.raw, SceneTable.chromeitem.rawValue, UInt64(id), $0)
    }
    let (title, symbol, label) = decodeMacChromeSpec(raw)
    let display = title.isEmpty ? (label.isEmpty ? "Action" : label) : title
    // The native action replaces its covered header. Scene admission excludes
    // that cover alone while retaining disabled, authored inert and modal checks.
    let enabled = snapshot.acceptsTarget(id, generation: node.generation) && (row.flags & (1 << 1)) == 0
    let item = MacToolbarHost.ItemSpec(identifier: "exact.chrome.\(id)", title: display,
      toolTip: macAdvisoryTitle(snapshot, id), symbolName: symbol.isEmpty ? nil : symbol,
      nodeId: id, enabled: enabled, leading: (row.flags & 1) == 0)
    return MacToolbarHost.Action(route: row.route, ordinal: row.ordinal, item: item)
  }
  let backChanged = appToolbarBack(host).map { changed.contains($0.id) || removed.contains($0.id) } ?? false
  guard updated || whole || routesChanged || modalChanged || backChanged || fieldChanged else { return }
  host.routeSheets.changedChrome()
  installMacToolbar(host, snapshot, win, th, th, host.routeRoots.toolbarRoutes,
    host.routeRoots.showBack, host.routeRoots.backRoute)
}
@MainActor private func installMacToolbar(_ host: SessionView, _ snapshot: Snapshot, _ win: NSWindow,
  _ source: MacToolbarHost, _ th: MacToolbarHost, _ activeRoutes: Set<UInt32>,
  _ showBack: Bool, _ backRoute: UInt32?) {
    let actions = source.actions.values
    let search = macToolbarSearch(host, snapshot, win, th, activeRoutes, actions)
    let items = actions.filter { action in
      !action.field && (activeRoutes.isEmpty || action.route == 0 || activeRoutes.contains(action.route))
    }.sorted {
      $0.item.leading != $1.item.leading ? $0.item.leading : $0.ordinal < $1.ordinal
    }.map(\.item)
    if let route = backRoute, route != 0,
      let chrome: ExactSceneChrome = snapshot.row(route, .chrome),
      chrome.header != 0, chrome.bar != 2, chrome.back != 0 {
      th.bindBack(chrome, in: snapshot, dialogOpen: appOpenDialogsCount(host) > 0)
    } else {
      th.back = nil
    }
    if items.isEmpty && !showBack && search == nil {
      th.sync(items: [], showBack: false)
      if win.toolbar === th.toolbar {
        let prevSize = win.contentView?.bounds.size ?? .zero
        win.toolbar = nil
        if prevSize.width > 0 && prevSize.height > 0 {
          win.setContentSize(prevSize)
        }
      }
      return
    }
    th.sync(items: items, showBack: showBack, search: search)
    if win.toolbar !== th.toolbar {
      // Preserve `SessionView`'s exact content size across `win.toolbar` attachment so AppKit
      // never adds a +32pt dead band below the laid-out scene (`Wave 5a B2`).
      let prevSize = win.contentView?.bounds.size ?? .zero
      if win is ExactWindow,
        let options = Bundle.main.object(forInfoDictionaryKey: "ExactWindow") as? [String: Any],
        options["compactToolbar"] as? Bool == true
      {
        win.toolbarStyle = .unifiedCompact
      }
      win.toolbar = th.toolbar
      if prevSize.width > 0 && prevSize.height > 0 {
        win.setContentSize(prevSize)
      }
    }
}
"#,
        );
        if selected.route_sheets && selected.captured.is_some() && !selected.origin {
            swift.push_str(
                r#"@MainActor func syncRouteToolbars(_ host: SessionView, _ snapshot: Snapshot) {
  guard let th = host.toolbarHostStorage as? MacToolbarHost else { return }
  for sheet in host.routeSheets.windows {
    guard let route = sheet.route else { continue }
    let owner = sheet.toolbarStorage as? MacToolbarHost
      ?? MacToolbarHost(identifier: "exact.sheet.\(ObjectIdentifier(sheet).hashValue)", host: host)
    sheet.toolbarStorage = owner
    let title = stringBytes { exact_snapshot_side_text(snapshot.raw, SceneTable.chrome.rawValue, UInt64(route), $0) }
    if sheet.title != title { sheet.title = title }
    installMacToolbar(host, snapshot, sheet, th, owner, [route], sheet.pushed, sheet.pushed ? route : nil)
  }
}
"#,
            );
        }
        swift.push_str(
            r#"
func appToolbarBack(_ host: SessionView) -> (id: UInt32, enabled: Bool)? {
  ((host.routeSheets.toolbar ?? host.toolbarHostStorage) as? MacToolbarHost)?.back
}
func appToolbarChromeRow(_ snapshot: Snapshot, _ id: UInt32) -> ExactSceneChromeItem? {
  (snapshot.row(id, .chromeitem) as ExactSceneChromeItem?).flatMap { ($0.flags & (1 << 5)) == 0 ? $0 : nil }
}
func isAppToolbarChromeNode(_ snapshot: Snapshot, _ id: UInt32) -> Bool {
  appToolbarChromeRow(snapshot, id) != nil
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func restoreMacCovers(_: SessionView, _: Snapshot, _: Revision, _: inout [UInt32]) {}\n\
             @inline(__always) func macHeaderCovered(_: Snapshot, _: UInt32) -> Bool { false }\n\
             @inline(__always) func syncAppToolbarChrome(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, whole: Bool, changed: Set<UInt32>, removed: [UInt32], reordered: Bool) {}\n\
             @inline(__always) func appToolbarBack(_ host: SessionView) -> (id: UInt32, enabled: Bool)? { nil }\n\
             @inline(__always) func isAppToolbarChromeNode(_ snapshot: Snapshot, _ id: UInt32) -> Bool { false }\n",
        );
    }

    if selected.material && selected.native_hints && selected.field {
        swift.push_str(include_str!("../swift/FieldMaterials.swift"));
    } else {
        swift.push_str(
            r#"struct MacFieldMaterials {
  @inline(__always) subscript(_ id: UInt32) -> NSView? { nil }
  @inline(__always) func place(_ field: NSView, _ node: ExactSceneNode, _ snapshot: Snapshot) {}
  @inline(__always) func remove(_ id: UInt32) {}
}
"#,
        );
    }
    if selected.material && selected.native_hints {
        emit_materials(swift);
    } else {
        swift.push_str(
            "@inline(__always) func isAppBackdropSubview(_ view: NSView) -> Bool { false }\n\
             @inline(__always) func macGlassContent(_ view: NSView) -> NSView? { nil }\n\
             @inline(__always) func macGlassOwner(_ view: NSView) -> UInt32? { nil }\n\
             struct MacMaterialCapture { mutating func prepare(_ view: NSView) {}\n func restore() {} }\n\
             struct MacGlassBackdrops {}\n\
             extension SessionView { @inline(__always) func prepareDialogGlass(_ opening: UInt32? = nil) {} }\n\
             @inline(__always) func removeAppMaterialFromBox(_ box: SceneBoxView, savingFor host: SessionView? = nil) {}\n\
             @inline(__always) func macHasMaterial(_ snapshot: Snapshot, _ id: UInt32) -> Bool { false }\n\
             @inline(__always) func applyAppMaterialOnBox(_ box: SceneBoxView, _ id: UInt32, _ snapshot: Snapshot, _ host: SessionView, closed: Bool) {}\n\
             @inline(__always) func refreshAppMaterialAppearance(_ box: SceneBoxView, _ ap: NSAppearance?) {}\n",
        );
    }

    if selected.caret_color {
        swift.push_str(
            r#"@MainActor func syncAppCaret(_ host: SessionView, field: UInt32? = nil) {
  guard let snapshot = host.snapshot, let id = field ?? host.activeFocusedMacNodeId(),
    let view = host.views[id],
    let editor = (view as? SceneTextAreaScroll)?.textArea
      ?? ((view as? NSTextField)?.currentEditor() as? NSTextView)
  else { return }
  // The window reuses its field editor, including its previous insertion point colour.
  var color = NSColor.textInsertionPointColor
  var current: UInt32? = id
  while let node = current {
    if let scope: ExactSceneColourScope = snapshot.row(node, .colourscope),
      scope.caret != SceneScopeAccent.inherit.rawValue {
      if scope.caret == SceneScopeAccent.rgba.rawValue {
        color = packedNSColor(macViewIsDark(view) ? scope.caret_dark : scope.caret_light)
      }
      break
    }
    current = UInt32(exactly: snapshot.parent(node))
  }
  if editor.insertionPointColor != color { editor.insertionPointColor = color }
}
@MainActor func syncAppCaretRevision(_ host: SessionView, _ revision: Revision, _ topology: Bool) {
  if topology || !revision.scopes.isEmpty || revision.removals.contains(where: {
    $0.table == SceneTable.colourscope.rawValue
  }) {
    syncAppCaret(host)
  }
}
"#,
        );
    } else {
        swift.push_str(
            r#"@inline(__always) func syncAppCaret(_ host: SessionView, field: UInt32? = nil) {}
@inline(__always) func syncAppCaretRevision(_ host: SessionView, _ revision: Revision, _ topology: Bool) {}
"#,
        );
    }
    if selected.scene_admission {
        swift.push_str(
            r#"@MainActor func applyAppColourScopes(
  _ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, whole: Bool,
  changed: Set<UInt32>, removed: [UInt32]
) {
  // A whole publication can retire scopes without explicit removal rows.
  var candidates = whole ? host.installedColourScopes : changed.intersection(host.installedColourScopes)
  candidates.formUnion(revision.scopes.map(\.node))
  for id in removed where host.installedColourScopes.contains(id) { candidates.insert(id) }
  guard !candidates.isEmpty else { return }
  var roots: [UInt32] = []
  for id in candidates {
    guard let view = host.views[id] else {
      host.installedColourScopes.remove(id)
      continue
    }
    let scope: ExactSceneColourScope? = snapshot.row(id, .colourscope)
    let desired = macSchemeAppearance(scope?.scheme ?? 0)
    if desired != nil { host.installedColourScopes.insert(id) }
    else { host.installedColourScopes.remove(id) }
    if view.appearance?.name != desired?.name {
      view.appearance = desired
      host.fieldMaterials[id]?.appearance = desired
      roots.append(id)
    }
  }
  if !roots.isEmpty {
    host.refreshAppearances(in: snapshot.subtree(roots))
  }
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func applyAppColourScopes(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, whole: Bool, changed: Set<UInt32>, removed: [UInt32]) {}\n",
        );
    }
}

fn emit_materials(swift: &mut String) {
    use std::fmt::Write;
    swift.push_str(include_str!("../swift/Materials.swift"));
    swift.push_str("\nprivate func macBackdrop(_ row: ExactSceneMaterial) -> MacMaterial? {\n  switch row.material {\n");
    for (index, name) in exact_schema::MATERIALS.iter().enumerate() {
        let native = exact_schema::material(name)
            .unwrap()
            .macos
            .trim_start_matches('~');
        let material = match native {
            "glass" | "glassClear" => format!(
                ".glass(clear: {}, prominent: false)",
                native == "glassClear"
            ),
            _ => format!(".blur(.{native})"),
        };
        writeln!(swift, "  case {}: return {material}", index + 1).unwrap();
    }
    swift.push_str("  default: break\n  }\n  switch row.button_style {\n");
    for (index, name) in exact_schema::BUTTON_STYLES.iter().enumerate() {
        let style = exact_schema::button_style(name).unwrap();
        if let Some(glass) = style.macos.trim_start_matches('~').strip_prefix("glass") {
            writeln!(
                swift,
                "  case {}: return .glass(clear: {}, prominent: {})",
                index + 1,
                name.contains("clear"),
                glass == "-accent"
            )
            .unwrap();
        }
    }
    swift.push_str("  default: return nil\n  }\n}\n");
}
