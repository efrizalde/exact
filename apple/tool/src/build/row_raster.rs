use std::path::{Path, PathBuf};

/// C header declarations for the opt-in `ibex3` app carrier (`exact-apple-session --features ibex-carrier`).
pub(super) const IBEX_CARRIER_C_HEADER: &str = "\
void *exact_ibex_carrier_create(const uint8_t *, size_t, const uint8_t *, size_t);\n\
bool exact_ibex_carrier_call(void *, const uint8_t *, size_t, const uint8_t *, size_t, const uint8_t **, size_t *);\n\
const uint8_t *exact_ibex_carrier_error(void *, size_t *);\n\
void exact_ibex_carrier_free(void *);\n\
bool exact_ibex_carrier_pump_session(void *, void *);\n";

/// Off-main `CoreEngine` worker C header declarations (`LLP 1250.001`, `P2`, `P9`).
pub const WORKER_ENGINE_C_HEADER: &str = "\
typedef void *(*ExactWorkerCtxCreate)(void);\n\
typedef void (*ExactWorkerCtxDrop)(void *);\n\
typedef void (*ExactWorkerStyledMeasure)(void *, const ExactSceneMeasureRun *, size_t, const ExactSceneMeasureParagraph *, const uint8_t *, size_t, float, ExactSceneMetrics *);\n\
void *exact_worker_create_styled_ctx_inputs(const uint8_t *, size_t, uint64_t, float, float, float, ExactWorkerCtxCreate, ExactWorkerCtxDrop, ExactWorkerStyledMeasure, void *);\n\
void exact_worker_set_wake(void *, void *, void (*)(void *), void (*)(void *));\n";

/// Off-main `CoreEngine` worker Swift lifecycle hooks (`LLP 1250.001`, `P9`).
pub(super) const WORKER_ENGINE_HOOKS: &str = "\
func attachWorkerHost(_ view: SessionView, _ session: UnsafeMutableRawPointer) { WorkerSessionHost.attach(to: view, session: session) }
func closeWorkerHost(_ view: SessionView) { WorkerSessionHost.detach(from: view) }
";

/// Returns whether a list, measured button or animated app should run the off-main `CoreEngine` worker (`LLP 1250.001`).
///
/// Automatically enabled on release Core products with lists or button measurements,
/// keeping `apps/hello` at 0 B delta (P9), unless explicitly disabled via
/// `EXACT_APPLE_WORKER=0` or `/apple/workerEngine: false` in `app.json`, or when an
/// unsupported companion feature (`field`, `ibex_carrier`, `tier2`, or `worlds`) would cast
/// the session handle as `*mut Session<CoreEngine>` instead of `*mut WorkerSession` (`P13`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn worker_engine_enabled(
    lists_or_buttons: bool,
    uses_transform: bool,
    clock: bool,
    own_core: bool,
    text_styles: bool,
    navigation: bool,
    native_hints: bool,
    field: bool,
    ibex_carrier: bool,
    tier2: bool,
    worlds: bool,
    development: bool,
    simulator: bool,
    app_dir: &Path,
) -> bool {
    if !(lists_or_buttons || uses_transform && clock)
        || !own_core
        || !text_styles
        || navigation
        || native_hints
        || field
        || ibex_carrier
        || tier2
        || worlds
    {
        return false;
    }
    if let Some(v) = std::env::var_os("EXACT_APPLE_WORKER") {
        return v == "1";
    }
    if let Some(flag) = std::fs::read_to_string(app_dir.join("app.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.pointer("/apple/workerEngine")?.as_bool())
    {
        return flag;
    }
    // Auto-enable on eligible release device builds; keep simulator/development acceptance harnesses
    // on synchronous main-thread drive unless explicitly opted in.
    !development && !simulator
}

/// Off-main list-row raster hooks for an opted-in list app (`LLP 1238.000` D4, P9).
/// They outrank `SessionView`'s private generic fallbacks without adding stored properties.
pub(super) const ROW_RASTER_HOOKS: &str = "\
func prepareRowRasterApply(_ view: SessionView, _ snapshot: Snapshot, _ touched: inout Set<UInt32>, _ gates: inout Set<UInt32>, _ geometry: inout [UInt32], _ replaced: inout [UInt32], _ reordered: inout [UInt32], _ moved: inout [UInt32], _ removed: [UInt32]) { RowRasterHost.prepareApply(view, snapshot: snapshot, touched: &touched, gates: &gates, geometry: &geometry, replaced: &replaced, reordered: &reordered, moved: &moved, removed: removed) }
func finishRowRasterApply(_ view: SessionView, _ snapshot: Snapshot) { RowRasterHost.finishApply(view, snapshot: snapshot) }
@MainActor func rowAccessElement(_ view: SessionView, _ node: ExactSceneNode, _ parent: UIView) -> UIAccessibilityElement { RowRasterHost.ensure(on: view).accessElement(node, parent) }
func setRowRasterScrollerActive(_ view: SessionView, _ scrollId: UInt32, _ active: Bool) { RowRasterHost.setScrollerActive(view, scrollId: scrollId, active: active) }
func checkRowRasterPendingScroll(_ view: SessionView, _ scroll: UIScrollView) { RowRasterHost.materializeApproachingRows(view, scroll: scroll) }
func refreshRowRasterTraits(_ view: SessionView) { RowRasterHost.refreshTraits(view) }
func closeRowRasterHost(_ view: SessionView) { RowRasterHost.detach(from: view) }
";

/// Returns whether a list app should enable the off-main row raster shelf (`LLP 1238.000`, `LLP 1250.002`).
///
/// Automatically enabled for release device virtualized list builds (`reports == true`), keeping
/// `apps/hello` (`reports == false`) at 0 B (`P9`), unless explicitly disabled via
/// `EXACT_APPLE_ROW_RASTER=0` or `/apple/rowRaster: false` in `app.json`.
pub(super) fn row_raster_enabled(
    reports: bool,
    development: bool,
    simulator: bool,
    app_dir: &Path,
) -> bool {
    if !reports {
        return false;
    }
    if let Some(v) = std::env::var_os("EXACT_APPLE_ROW_RASTER") {
        return v == "1";
    }
    if let Some(flag) = std::fs::read_to_string(app_dir.join("app.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.pointer("/apple/rowRaster")?.as_bool())
    {
        return flag;
    }
    !development && !simulator
}

pub(super) fn emit_row_raster_hooks(
    out: &mut String,
    heading: bool,
    typography: bool,
    text_styles: bool,
    images: bool,
) {
    out.push_str(ROW_RASTER_HOOKS);
    if heading {
        let weight_expr = if text_styles {
            "h.weight"
        } else {
            "h.weight >= 600 ? 700 : 400"
        };
        out.push_str(&format!(
            "func rowRasterHeadingTableMask(_: Snapshot.Type) -> UInt64 {{ 1 << SceneTable.heading.rawValue }}\n\
             func rowRasterHeadingSpec(_ snapshot: Snapshot, _ id: UInt32) -> (size: Float, weight: UInt32)? {{\n\
             \x20 guard let h: ExactSceneHeading = snapshot.row(id, .heading) else {{ return nil }}\n\
             \x20 return (h.size, {weight_expr})\n\
             }}\n",
        ));
    }
    if typography {
        out.push_str(
            "func rowRasterTextStyle(_ snapshot: Snapshot, _ id: UInt32) -> RowRasterTextStyle? {\n\
             \x20 guard let row: ExactSceneTextStyle = snapshot.row(id, .textstyle) else { return RowRasterTextStyle() }\n\
             \x20 guard row.hyphens != SceneKernelHyphens.auto.rawValue && (row.family <= 2 || row.family == 5 || row.family == 6) && row.spacing == 0 && row.decoration == 0 && row.direction <= 2 && row.whitespace <= 4 else { return nil }\n\
             \x20 let align: UInt8 = row.alignment == 1 ? 4 : (row.alignment == 2 ? 1 : (row.alignment == 3 ? 2 : (row.alignment == 4 ? 3 : 0)))\n\
             \x20 let lines = row.whitespace == 2 ? 1 : row.clamp\n\
             \x20 let ellipsis = lines > 0 && row.overflow == 1\n\
             \x20 let lh = row.line_height_set != 0 ? CGFloat(row.line_height) : nil\n\
             \x20 let rtl = row.direction == 2 || ((snapshot.node(id)?.flags ?? 0) & SceneFlag.layoutRtl != 0)\n\
             \x20 let mono = row.family == 5 || row.family == 6\n\
             \x20 return RowRasterTextStyle(weight: row.weight, italic: row.slant == 1, alignment: align, clamp: lines, ellipsis: ellipsis, tabularNums: row.numeric == 1, lineHeight: lh, rtl: rtl, monospace: mono, whiteSpace: UInt8(row.whitespace))\n\
             }\n",
        );
    } else if text_styles {
        out.push_str(
            "func rowRasterTextStyle(_ snapshot: Snapshot, _ id: UInt32) -> RowRasterTextStyle? {\n\
             \x20 guard let row: ExactSceneTextStyle = snapshot.row(id, .textstyle) else { return RowRasterTextStyle() }\n\
             \x20 guard row.alignment <= 5 else { return nil }\n\
             \x20 let align: UInt8 = row.alignment == 1 ? 4 : (row.alignment == 2 ? 1 : (row.alignment == 3 ? 2 : (row.alignment == 4 ? 3 : 0)))\n\
             \x20 let rtl = ((snapshot.node(id)?.flags ?? 0) & SceneFlag.layoutRtl) != 0\n\
             \x20 return RowRasterTextStyle(weight: row.weight, alignment: align, rtl: rtl)\n\
             }\n",
        );
    }
    if images {
        out.push_str(
            "func coordinateImageDecodedBudget(_ view: SessionView, limitBytes: Int) { view.imageLoader.setDecodedLimit(limitBytes) }\n\
             func trimImageDecodedCache(_ view: SessionView, to targetBytes: Int) { view.imageLoader.trimDecodedCache(to: targetBytes) }\n\
             func rowRasterCachedAsset(_ view: SessionView, _ snapshot: Snapshot, _ id: UInt32, _ generation: UInt32, _ rect: CGRect, _ scale: CGFloat) -> (CGImage, RowRasterImageContentMode, CGFloat, CGSize?)? {\n\
             \x20 guard let src: ExactSceneImageSource = snapshot.row(id, .imagesource), src.kind == 0 || src.kind == 1 else { return nil }\n\
             \x20 let name = stringBytes { exact_images_snapshot_source(snapshot.raw, id, $0) }\n\
             \x20 guard !name.isEmpty, rect.width > 0, rect.height > 0 else { return nil }\n\
             \x20 let style: ExactSceneImageStyle? = snapshot.row(id, .imagestyle)\n\
             \x20 guard (style?.tint ?? 0) == 0 else { return nil }\n\
             \x20 let fit = style?.fit ?? 0\n\
             \x20 guard fit <= 3 else { return nil }\n\
             \x20 let pixels = CGSize(width: max(1, ceil(rect.width * scale)), height: max(1, ceil(rect.height * scale)))\n\
             \x20 let loaded: LoadedImage?\n\
             \x20 if src.kind == 1 {\n\
             \x20   loaded = view.imageLoader.cachedAssetLoaded(named: name, pixels: pixels)\n\
             \x20 } else if let url = URL(string: name), let scheme = url.scheme?.lowercased(), scheme == \"http\" || scheme == \"https\" {\n\
             \x20   loaded = view.imageLoader.cachedRemoteLoaded(url: url, pixels: pixels, fit: fit, scale: scale)\n\
             \x20 } else {\n\
             \x20   loaded = nil\n\
             \x20 }\n\
             \x20 guard let loaded, let cg = loaded.image.cgImage else { return nil }\n\
             \x20 let mode: RowRasterImageContentMode = fit == 2 ? .aspectFit : (fit == 3 ? .aspectFill : .fill)\n\
             \x20 let paint: ExactScenePaint? = snapshot.row(id, .paint)\n\
             \x20 let r = paint.map { CGFloat(max(0, $0.top_left_x)) } ?? 0\n\
             \x20 return (cg, mode, r, loaded.natural)\n\
             }\n\
             func rowRasterReportNaturalSize(_ view: SessionView, _ snapshot: Snapshot, _ id: UInt32, _ generation: UInt32, _ natural: CGSize) {\n\
             \x20 guard let src: ExactSceneImageSource = snapshot.row(id, .imagesource) else { return }\n\
             \x20 let name = stringBytes { exact_images_snapshot_source(snapshot.raw, id, $0) }\n\
             \x20 guard !name.isEmpty else { return }\n\
             \x20 view.reportNaturalImageSize(id: id, generation: generation, kind: src.kind, source: name, size: natural)\n\
             }\n\
             func rowRasterPendingAsset(_ view: SessionView, _ snapshot: Snapshot, _ id: UInt32, _ generation: UInt32, _ rect: CGRect, _ scale: CGFloat) -> RowRasterPendingAsset? {\n\
             \x20 guard let src: ExactSceneImageSource = snapshot.row(id, .imagesource), src.kind == 0 || src.kind == 1 else { return nil }\n\
             \x20 let style: ExactSceneImageStyle? = snapshot.row(id, .imagestyle)\n\
             \x20 guard (style?.tint ?? 0) == 0 else { return nil }\n\
             \x20 let fit = style?.fit ?? 0\n\
             \x20 guard fit <= 3 else { return nil }\n\
             \x20 guard rect.width > 0, rect.height > 0 else { return nil }\n\
             \x20 let name = stringBytes { exact_images_snapshot_source(snapshot.raw, id, $0) }\n\
             \x20 guard !name.isEmpty else { return nil }\n\
             \x20 if src.kind == 0 {\n\
             \x20   guard let url = URL(string: name), let scheme = url.scheme?.lowercased(), scheme == \"http\" || scheme == \"https\" else { return nil }\n\
             \x20 }\n\
             \x20 let pixels = CGSize(width: max(1, ceil(rect.width * scale)), height: max(1, ceil(rect.height * scale)))\n\
             \x20 let mode: RowRasterImageContentMode = fit == 2 ? .aspectFit : (fit == 3 ? .aspectFill : .fill)\n\
             \x20 let paint: ExactScenePaint? = snapshot.row(id, .paint)\n\
             \x20 let r = paint.map { CGFloat(max(0, $0.top_left_x)) } ?? 0\n\
             \x20 return RowRasterPendingAsset(nodeId: id, nodeGeneration: generation, kind: src.kind, name: name, pixels: pixels, fit: fit, scale: scale, mode: mode, cornerRadius: r)\n\
             }\n\
             func rowRasterWarmAsset(_ view: SessionView, _ asset: RowRasterPendingAsset, onScreen: Bool, _ done: @escaping (CGImage?) -> Void) -> (NSString, UUID)? {\n\
             \x20 let priority: ImagePriority = onScreen ? .visible : .lookahead\n\
             \x20 let finish: (Result<LoadedImage, Error>) -> Void = { [weak view] result in\n\
             \x20   switch result {\n\
             \x20   case .success(let loaded):\n\
             \x20     view?.reportNaturalImageSize(id: asset.nodeId, generation: asset.nodeGeneration, kind: asset.kind, source: asset.name, size: loaded.natural)\n\
             \x20     done(loaded.image.cgImage)\n\
             \x20   case .failure(let error):\n\
             \x20     let cancelled = (error as? URLError)?.code == .cancelled || (error as NSError).code == NSURLErrorCancelled\n\
             \x20     if !cancelled {\n\
             \x20       view?.reportImageFailure(id: asset.nodeId, generation: asset.nodeGeneration, kind: asset.kind, source: asset.name)\n\
             \x20       NSLog(\"Exact refused image: %@; check the source and response\", error.localizedDescription)\n\
             \x20     }\n\
             \x20   }\n\
             \x20 }\n\
             \x20 if asset.kind == 0, let url = URL(string: asset.name) {\n\
             \x20   return view.imageLoader.loadRemoteForRaster(url, pixels: asset.pixels, fit: asset.fit, scale: asset.scale, priority: priority, done: finish)\n\
             \x20 }\n\
             \x20 return view.imageLoader.loadAsset(asset.name, pixels: asset.pixels, priority: priority, done: finish)\n\
             }\n\
             func rowRasterUpdateAssetPriority(_ view: SessionView, _ key: NSString, _ ticket: UUID, onScreen: Bool) {\n\
             \x20 view.imageLoader.updateRemotePriorityForRaster(key, ticket, to: onScreen ? .visible : .lookahead)\n\
             }\n\
             func rowRasterCancelAsset(_ view: SessionView, _ key: NSString, _ ticket: UUID) {\n\
             \x20 if view.imageLoader.cancelRemoteForRaster(key, ticket) { return }\n\
             \x20 view.imageLoader.cancelAsset(key, ticket)\n\
             }\n",
        );
    }
}

/// Appends the opt-in `apple/row-raster/*.swift` sources when enabled (`P9`).
pub(super) fn attach_row_raster_sources(
    reports: bool,
    development: bool,
    simulator: bool,
    app_dir: &Path,
    root: &Path,
    sources: &mut Vec<PathBuf>,
) -> bool {
    let enabled = row_raster_enabled(reports, development, simulator, app_dir);
    if enabled {
        sources.extend([
            root.join("apple/row-raster/RowRasterShelf.swift"),
            root.join("apple/row-raster/RowRasterPainter.swift"),
            root.join("apple/row-raster/RasterRowHostView.swift"),
            root.join("apple/row-raster/RowRasterHost.swift"),
        ]);
    }
    enabled
}

/// Appends optional Swift bridge headers and sources for selected capabilities (`P9`).
pub(crate) fn attach_optional_bridges(
    app_dir: &Path,
    ibex_carrier: bool,
    flags: (bool, bool, bool, bool, bool),
    root: &Path,
    header: &mut String,
    sources: &mut Vec<PathBuf>,
) -> bool {
    let (gestures, layout_pan, reports, development, simulator) = flags;
    if layout_pan {
        sources.push(root.join("apple/transform/LayoutPan.swift"));
    }
    if ibex_carrier {
        header.push_str(IBEX_CARRIER_C_HEADER);
        sources.push(root.join("apple/swift/IbexCarrier.swift"));
    }
    if gestures {
        header.push_str(super::GESTURE_BRIDGE_C_HEADER);
        sources.push(root.join("apple/swift/GestureBridge.swift"));
    }
    attach_row_raster_sources(reports, development, simulator, app_dir, root, sources)
}

/// Emit `Links.swift` for a list app with or without off-main row raster (`LLP 1238.000` D4).
pub fn emit_row_raster_list_links(row_raster: bool) -> String {
    let mut out = super::launch_hooks(false, false, false, false, false);
    out += "func appLinks(_ openAtCreation: Bool) -> UnsafeMutableRawPointer? { nil }\n";
    out += "func installAppInputs(_ session: UnsafeMutableRawPointer) -> Bool { true }\n";
    out += &super::create_app_session("exact_session_create", "measureText", false);
    super::window_hooks::select_menus(&mut out, &mut Vec::new(), false, false, false, false);
    super::SwiftHooks {
        row_recycle: true,
        row_raster,
        scroll: true,
        ..Default::default()
    }
    .emit(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::super::SwiftHooks;

    #[test]
    fn row_raster_hooks_are_absent_unless_opted_in() {
        let mut default_list = String::new();
        SwiftHooks {
            row_recycle: true,
            ..SwiftHooks::default()
        }
        .emit(&mut default_list);
        assert!(
            !default_list.contains("RowRasterHost"),
            "default list apps stay off row raster until opted in (P9)"
        );

        let mut opted_in = String::new();
        SwiftHooks {
            row_recycle: true,
            row_raster: true,
            images: true,
            ..SwiftHooks::default()
        }
        .emit(&mut opted_in);
        assert!(opted_in.contains("RowRasterHost.prepareApply("));
        assert!(opted_in.contains("RowRasterHost.detach(from: view)"));
        assert!(opted_in.contains("coordinateImageDecodedBudget"));
        assert!(opted_in.contains("trimImageDecodedCache"));

        let mut typo = String::new();
        SwiftHooks {
            row_recycle: true,
            row_raster: true,
            typography: true,
            ..SwiftHooks::default()
        }
        .emit(&mut typo);
        assert!(typo.contains("row.family <= 2 || row.family == 5 || row.family == 6"));
        assert!(typo.contains("let mono = row.family == 5 || row.family == 6"));
        assert!(typo.contains("row.whitespace <= 4"));
        assert!(typo.contains("row.hyphens != SceneKernelHyphens.auto.rawValue"));
        assert!(typo.contains("whiteSpace: UInt8(row.whitespace)"));
        assert!(!typo.contains("row.family <= 4"));
        assert!(!typo.contains("monospace: row.family == 4"));
        assert!(!typo.contains("rowRasterHeadingSpec"));

        let mut full = String::new();
        SwiftHooks {
            row_recycle: true,
            row_raster: true,
            heading: true,
            text_styles: true,
            typography: true,
            images: true,
            ..SwiftHooks::default()
        }
        .emit(&mut full);
        assert!(full.contains("func rowRasterHeadingTableMask(_: Snapshot.Type) -> UInt64"));
        assert!(full.contains("return (h.size, h.weight)"));
        assert!(full.contains("guard fit <= 3 else { return nil }"));
        assert!(
            full.contains("cachedRemoteLoaded(url: url, pixels: pixels, fit: fit, scale: scale)")
        );
        assert!(full.contains(
            "loadRemoteForRaster(url, pixels: asset.pixels, fit: asset.fit, scale: asset.scale, priority: priority"
        ));
        assert!(full.contains("rowRasterReportNaturalSize("));
        assert!(full.contains("rowRasterUpdateAssetPriority("));
        assert!(full.contains("Exact refused image:"));

        let mut heading_no_styles = String::new();
        SwiftHooks {
            row_recycle: true,
            row_raster: true,
            heading: true,
            text_styles: false,
            ..SwiftHooks::default()
        }
        .emit(&mut heading_no_styles);
        assert!(heading_no_styles.contains("return (h.size, h.weight >= 600 ? 700 : 400)"));
    }

    #[test]
    fn launch_hooks_use_transport_app_delegate_and_delivery_hooks_transfer_single_open_1240_002() {
        let release_transport = super::super::launch_hooks(false, false, true, false, false);
        assert!(release_transport.contains("typealias LaunchAppDelegate = TransportAppDelegate"));
        assert!(!release_transport.contains("class LaunchAppDelegate"));

        let release_plain = super::super::launch_hooks(false, false, false, false, false);
        assert!(release_plain.contains("typealias LaunchAppDelegate = UIResponder"));
        assert!(!release_plain.contains("TransportAppDelegate"));
        assert!(
            release_plain.contains("func observeLaunchForeground(_ screen: ScreenController) {}")
        );
        // Leave the foreground hook to `LaunchObservation.swift` when launch marks are on
        let marked = super::super::launch_hooks(true, false, true, false, true);
        assert!(!marked.contains("observeLaunchForeground"));

        let mut deliv = String::new();
        SwiftHooks {
            delivery: super::super::DeliveryHooks::View,
            ..SwiftHooks::default()
        }
        .emit(&mut deliv);
        assert!(
            deliv.contains("func prepareScreenDeliveryPlan(_ screen: ScreenController) -> Data?")
        );
        assert!(deliv.contains("DeliveryHost.transfer(from: screen, to: view)"));
    }

    #[test]
    fn worker_engine_disqualifies_incompatible_companion_features() {
        let dir = std::path::Path::new(".");
        // Baseline eligible release device core virtualized list app enables worker engine.
        assert!(super::worker_engine_enabled(
            true, false, false, true, true, false, false, false, false, false, false, false, false,
            dir,
        ));
        // Eligible release device core translate + clock app enables worker engine too.
        assert!(super::worker_engine_enabled(
            false, true, true, true, true, false, false, false, false, false, false, false, false,
            dir,
        ));
        // Each incompatible companion feature (`field`, `ibex_carrier`, `tier2`, `worlds`)
        // must fail-closed to false so `*mut WorkerSession` is never cast to `*mut Session`.
        assert!(!super::worker_engine_enabled(
            true, false, false, true, true, false, false, true, false, false, false, false, false,
            dir,
        ));
        assert!(!super::worker_engine_enabled(
            true, false, false, true, true, false, false, false, true, false, false, false, false,
            dir,
        ));
        assert!(!super::worker_engine_enabled(
            true, false, false, true, true, false, false, false, false, true, false, false, false,
            dir,
        ));
        assert!(!super::worker_engine_enabled(
            true, false, false, true, true, false, false, false, false, false, true, false, false,
            dir,
        ));
    }
}
