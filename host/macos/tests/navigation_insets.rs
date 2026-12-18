use exact_macos::{
    build::{emit_links, select_for_plan},
    MacosAppConfig,
};
use std::path::Path;

#[cfg(target_os = "macos")]
#[test]
fn appkit_reuses_unchanged_row_drawing_at_both_scales() {
    let borders = include_str!("../swift/Borders.swift");
    let text = include_str!("../swift/Text.swift");
    run_appkit(&[
        &borders[..borders.find("func macPaintMatches").unwrap()],
        &text[text.find("func macViewAppearance").unwrap()..],
        include_str!("../swift/IdentifiedView.swift"),
        include_str!("../../../apple/vectors/swift/VectorRecord.swift"),
        include_str!("../swift/Vectors.swift"),
        exact_scene::EXGL_SWIFT,
        include_str!("../../../apple/selection/GlyphLayout.swift"),
        include_str!("../swift/GlyphText.swift"),
        include_str!("RowDrawing.swift"),
    ]);
}

#[cfg(target_os = "macos")]
#[test]
fn grouped_card_lines_follow_visible_rows_and_author_edges() {
    run_appkit(&[
        include_str!("../swift/GroupedLines.swift"),
        include_str!("GroupedLines.swift"),
    ]);
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_navigation_scroll_keeps_native_range_and_indicator_clearance() {
    // On a logged-in Mac the native wheel implementation can start a
    // tracking loop that needs real input before it returns.
    let scroll = include_str!("../swift/Scroll.swift").replace(
        "final class SceneScrollView: NSScrollView",
        "final class SceneScrollView: RecordingScrollView",
    );
    let input = include_str!("../swift/Input.swift");
    assert!(input.contains("OutsideOfEventStream, resting: true)"));
    assert!(input.contains("if resting, appDefersRestingPointer(hit) { return }"));
    assert!(!input.contains("SceneScrollView"));
    run_appkit(&[
        &scroll,
        include_str!("../swift/NoInspectorReader.swift"),
        include_str!("../swift/SectionHeaders.swift"),
        include_str!("../swift/Reveal.swift"),
        include_str!("ScrollInsets.swift"),
        include_str!("SheetClearance.swift"),
    ]);
}

#[cfg(target_os = "macos")]
#[test]
fn spring_link_rechecks_the_window_hit_and_presented_destination() {
    let controls = include_str!("../swift/Controls.swift");
    let spring = include_str!("../swift/SpringLinks.swift");
    assert!(controls.contains("wasPressed && acceptsPointerPress(at: event.locationInWindow)"));
    assert!(spring.contains("acceptsPointerPress(at: point)"));
    run_appkit(&[
        include_str!("../swift/WindowHit.swift"),
        include_str!("../../../apple/swift/LinkOffer.swift"),
        include_str!("../swift/DragLinks.swift"),
        spring,
        include_str!("SpringLinkProbe.swift"),
    ]);
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_frame_wakes_follow_the_active_display_link() {
    run_appkit(&[
        include_str!("../swift/Wake.swift"),
        include_str!("FrameWindow.swift"),
    ]);
}

#[cfg(target_os = "macos")]
fn run_appkit(parts: &[&str]) {
    use std::{fs, process::Command};
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.swift");
    fs::write(&source, parts.join("\n")).unwrap();
    let output = Command::new("xcrun")
        .arg("swift")
        .arg(source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn navigation_scroll_insets_link_only_for_native_viewport_sessions() {
    let cfg = MacosAppConfig::defaults_for("apple-navigation");
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-navigation/app.contract");
    let plan = contract::compile_path(&source).unwrap();
    let selected = select_for_plan(&plan, &cfg, true);
    let (_, swift) = emit_links(&selected);
    assert!(swift.contains("exact_session_navigation_clearance("));
    assert!(swift.contains("row.scroll != 0"));
    assert!(selected.scroll_indicators);
    assert!(
        swift.contains("(hit?.enclosingScrollView as? SceneScrollView)?.isLiveScrolling == true")
    );
    let label = contract::compile("component App\n  view\n    text \"Plain\"\n").unwrap();
    let no_scroll = select_for_plan(&label, &cfg, true);
    assert!(!no_scroll.scroll);
    let links = emit_links(&no_scroll).1;
    assert!(links.contains("func appDefersRestingPointer(_ hit: NSView?) -> Bool { false }"));
    assert!(!links.contains("SceneScrollView"));
    let plain =
        contract::compile("component App\n  view\n    scroll height=120\n      text \"Plain\"\n")
            .unwrap();
    let simple = select_for_plan(&plain, &cfg, true);
    assert!(!simple.scroll_indicators);
    assert!(!emit_links(&simple).1.contains("ExactSceneScrollPolicy"));
    for attr in exact_schema::safe_area::SCROLL_PROPERTIES {
        let (key, value) = match attr {
            exact_schema::PropId::ScrollInsetAdjustment => ("inset-adjustment", "never"),
            exact_schema::PropId::ScrollIndicatorAdjustment => ("indicator-adjustment", "none"),
            exact_schema::PropId::ScrollVerticalIndicatorInsets => {
                ("vertical-indicator-insets", "4px")
            }
            exact_schema::PropId::ScrollHorizontalIndicatorInsets => {
                ("horizontal-indicator-insets", "1px")
            }
            _ => ("content-inset", "-1px 4px"),
        };
        let plan = contract::compile(&format!(
            "component App\n  view\n    scroll height=120 -exact-scroll-{key}=\"{value}\"\n      text \"Row\"\n"
        )).unwrap();
        let with_policy = select_for_plan(&plan, &cfg, true);
        let links = emit_links(&with_policy).1;
        assert!(
            with_policy.native_hints && links.contains("ExactSceneScrollPolicy"),
            "{key}"
        );
    }
    let mut origin = selected;
    origin.origin = true;
    assert!(emit_links(&origin)
        .1
        .contains("exact_origin_view_scroll_quiet(session, node, lo, hi)"));
    assert!(!emit_links(&origin)
        .1
        .contains("exact_session_navigation_clearance("));
}

#[cfg(target_os = "macos")]
#[test]
fn image_extension_follows_the_local_title_bar_with_one_bitmap() {
    let cfg = MacosAppConfig::defaults_for("apple-images");
    let plain = contract::compile("component App\n  view\n    text \"Plain\"\n").unwrap();
    let (_, links) = emit_links(&select_for_plan(&plain, &cfg, true));
    assert!(!links.contains("enum ImagePixels"));
    for edges in ["", " -exact-safe-area-extend=\"top start\""] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    image \"symbol:star\"{edges}\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &cfg, true);
        let (_, swift) = emit_links(&selected);
        assert!(swift.contains("enum ImagePixels"));
        assert_eq!(
            swift.contains("NSBackgroundExtensionView()"),
            !edges.is_empty()
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.swift");
    std::fs::write(
        &source,
        concat!(
            include_str!("../../../apple/image-pipeline/ImagePixels.swift"),
            include_str!("../swift/IdentifiedView.swift"),
            include_str!("../swift/Borders.swift"),
            include_str!("../swift/Images.swift"),
            include_str!("../../../apple/image-pipeline/ImageEdges.swift"),
            include_str!("ImageEdges.swift"),
            include_str!("../../../apple/swift/ImageLoad.swift"),
            include_str!("../swift/ImageEvents.swift"),
            include_str!("ImageResults.swift"),
        ),
    )
    .unwrap();
    let header = dir.path().join("Scene.h");
    std::fs::write(&header, exact_scene_images::C_HEADER).unwrap();
    let output = std::process::Command::new("xcrun")
        .args(["swift", "-import-objc-header"])
        .arg(header)
        .arg(source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn route_owner_retry_keeps_the_latest_sample_or_clear_for_the_live_generation() {
    run_appkit(&[
        include_str!("../swift/PlainSheet.swift"),
        include_str!("../swift/RouteOwners.swift"),
        include_str!("RouteOwnerDelivery.swift"),
    ]);
}

#[cfg(target_os = "macos")]
#[test]
fn root_order_stops_at_mounted_views() {
    let applier = include_str!("../swift/Applier.swift");
    let start = applier
        .find("  private func orderedDirectChildren")
        .unwrap();
    let end = applier.find("  func refreshAllAppearances").unwrap();
    run_appkit(&[
        "import AppKit\nfinal class SessionView: NSView {\n  var views: [UInt32: NSView] = [:]",
        &applier[start..end],
        "}",
        include_str!("RootOrder.swift"),
    ]);
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_toolbar_chrome_skips_passive_readouts() {
    let cfg = MacosAppConfig::defaults_for("apple-navigation");
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-navigation/app.contract");
    let plan = contract::compile_path(&source).unwrap();
    let mut selected = select_for_plan(&plan, &cfg, true);
    selected.nav_chrome = true;
    selected.route_sheets = false;
    let (_, links) = emit_links(&selected);
    let start = links.find("func appToolbarChromeRow(").unwrap();
    let end = links[start..]
        .find("func isAppToolbarChromeNode(")
        .and_then(|i| links[start + i..].find("}\n").map(|j| start + i + j + 2))
        .unwrap();
    let helper_fns = &links[start..end];
    assert!(
        links.contains("guard let row = appToolbarChromeRow(snapshot, id)"),
        "syncAppToolbarChrome must filter rows through shared appToolbarChromeRow"
    );
    let probe = format!(
        r#"import Foundation
enum SceneTable: UInt32 {{ case chromeitem = 1 }}
struct ExactSceneChromeItem {{ var flags: UInt32 }}
final class Snapshot {{
  var items: [UInt32: ExactSceneChromeItem] = [:]
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {{ items[id] as? T }}
}}
{helper_fns}
let snap = Snapshot()
snap.items[1] = ExactSceneChromeItem(flags: 1)
snap.items[2] = ExactSceneChromeItem(flags: 1 | (1 << 5))
snap.items[4] = ExactSceneChromeItem(flags: 1 | (1 << 1))
precondition(appToolbarChromeRow(snap, 1) != nil && isAppToolbarChromeNode(snap, 1), "interactive chrome item must pass")
precondition(appToolbarChromeRow(snap, 2) == nil && !isAppToolbarChromeNode(snap, 2), "passive readout must not pass shared filter")
precondition(appToolbarChromeRow(snap, 3) == nil && !isAppToolbarChromeNode(snap, 3), "missing row must return nil/false")
precondition(appToolbarChromeRow(snap, 4) != nil && isAppToolbarChromeNode(snap, 4), "disabled action remains a toolbar chrome node")
"#
    );
    run_appkit(&[&probe]);
}

#[test]
fn named_scroll_uses_automatic_insets_without_a_viewport_declaration() {
    let source = r#"
routes nav
  home "/"
component App
  state rows = range(80)
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` navigationBar="auto" TARGET
          list id="rows" virtualized=true width=200 height=100 estimated-item-height=40
            for i in rows key=i
              row height=40
                text `Row ${i}`
"#;
    for named in [false, true] {
        let attr = if named {
            r#"navigationScroll="rows""#
        } else {
            ""
        };
        let plan = contract::compile(&source.replace("TARGET", attr)).unwrap();
        for worker in [false, true] {
            let mut cfg = MacosAppConfig::defaults_for("Rows");
            cfg.worker_engine = worker;
            let selected = select_for_plan(&plan, &cfg, true);
            assert_eq!(selected.worker_engine, worker);
            assert!(!selected.viewport && !selected.native_chain);
            let (header, swift) = emit_links(&selected);
            assert_eq!(swift.contains("exact_session_navigation_clearance("), named);
            assert_eq!(
                header.contains("exact_worker_navigation_clearance("),
                worker && named
            );
        }
    }
}
