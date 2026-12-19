use super::SwiftHooks;

#[test]
fn scroll_drag_start_selects_only_the_uikit_delegate_and_shown_input() {
    let source = r#"component App:
  state moving = false
  action grab:
    moving = true
  view:
    scroll height=120 scrolldragstart=grab:
      text (moving ? "Moving" : "Today")
"#;
    for (binding, listens) in [("scrolldragstart=grab", true), ("", false)] {
        let plan = contract::compile(&source.replace("scrolldragstart=grab", binding)).unwrap();
        crate::admit::admit_ios_plan(&plan, &crate::root(), false).unwrap();
        let reports = crate::selection::reports(&plan);
        let native_hints = crate::selection::native_hints(&plan);
        assert_eq!(reports, listens);
        assert_eq!(native_hints, listens);
        let inputs = crate::build::CapturedInputs::for_plan(&plan, false, true, false, false);
        assert_eq!(inputs.unwrap().shown, listens);
        let mut sources = Vec::new();
        crate::build::captured_inputs::add_event_sources(&mut sources, &plan, false, false, false);
        assert_eq!(
            sources.iter().any(|p| p.ends_with("NativeInput.swift")),
            listens
        );
        for (canvas, origin) in [(true, false), (false, true)] {
            let refusal = crate::build::sharing::command_refusal(&plan, canvas, origin);
            assert_eq!(refusal.is_some(), listens);
        }
        let mut links = String::new();
        SwiftHooks {
            scroll: true,
            native_hints,
            row_recycle: reports,
            owner: crate::build::swift_hooks::owner_policy(&plan),
            ..Default::default()
        }
        .emit(&mut links);
        assert_eq!(links.contains(".scrolldragstart"), listens);
        assert!(!links.contains("typealias PlatformScroll = CompletionScroll"));
        assert_eq!(
            exact_core_link::emit_appkit(&plan, false, false, true, true).is_err(),
            listens
        );
    }
    let column = contract::compile(&source.replace("scroll height", "column height")).unwrap();
    let refusals = crate::admit::admit_ios_plan(&column, &crate::root(), false).unwrap_err();
    assert!(refusals
        .iter()
        .any(|r| r.message.contains("handlers.scrolldragstart-target")));
}

#[test]
fn scroll_edge_hooks_are_emitted_only_when_selected() {
    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    assert!(!plain.contains("scrollEdgeFaceHook"));
    assert!(!plain.contains("ScrollEdge"));
    assert!(!plain.contains("restoreBarEdge"));

    let mut wired = String::new();
    SwiftHooks {
        appearance: true,
        scroll_edge: true,
        ..SwiftHooks::default()
    }
    .emit(&mut wired);
    assert!(wired.contains("func restoreBarEdge"));
    assert!(wired.contains(crate::build::SCROLL_EDGE_HOOKS));
}

#[test]
fn refresh_hooks_are_opt_in_and_ios_admission_accepts_refresh_on_scroll_and_list() {
    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    for forbidden in [
        "RefreshHost",
        "syncRefresh",
        "flushPendingBeginRefreshing",
        "beginRefreshPostedTurn",
        "reconcileRefresh",
        "retireRefresh",
        "resetRecycledRefresh",
        "detachRefreshHost",
        "refreshFaceHook",
    ] {
        assert!(
            !plain.contains(forbidden),
            "default SwiftHooks must not emit refresh hook `{forbidden}`"
        );
    }

    let mut wired = String::new();
    SwiftHooks {
        refresh: true,
        row_recycle: true,
        ..SwiftHooks::default()
    }
    .emit(&mut wired);
    assert!(
        wired.contains("func closeRefreshHost(_ view: SessionView) { view.detachRefreshHost() }")
    );
    assert!(wired.contains(
        "func refreshFaceHook(_ view: SessionView, _ id: UInt32) { view.syncRefresh(id) }"
    ));
    assert!(wired.contains("func flushPendingBeginRefreshingHook(_ view: SessionView) { view.flushPendingBeginRefreshing() }"));
    assert!(wired.contains("func beginRefreshPostedTurnHook(_ view: SessionView) -> UInt64 { view.beginRefreshPostedTurn() }"));
    assert!(wired.contains("func reconcileRefreshHost(_ view: SessionView, _ turn: UInt64) { view.reconcileRefresh(completedTurn: turn) }"));
    assert!(wired.contains("func retireRefreshHook(_ view: SessionView, _ id: UInt32, _ child: UIView, _ keepingDisplay: Bool) { view.retireRefresh(id, child, keepingDisplay: keepingDisplay) }"));
    assert!(wired.contains("func resetRecycledRefreshHook(_ view: SessionView, _ id: UInt32, _ child: UIView) { view.resetRecycledRefresh(id, child) }"));

    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let hello = contract::compile_path(&repo_root.join("apps/hello/app.contract")).unwrap();
    let hello = exact_plan::Plan::decode(&hello.encode()).unwrap();
    assert!(!exact_core_link::plan_uses_refresh(&hello));
    assert!(crate::build::CapturedInputs::for_plan(&hello, false, false, false, false).is_none());

    for (name, src) in [
        (
            "scroll",
            r#"component App
  state busy = false
  action onRefresh
    busy = true
  view
    scroll refresh=onRefresh refreshing=busy height=200
      text "Feed"
"#,
        ),
        (
            "list",
            r#"component App
  state busy = false
  state items = ["a", "b"]
  action onRefresh
    busy = true
  view
    list refresh=onRefresh refreshing=busy height=200
      for item in items key=item
        text item
"#,
        ),
        (
            "prop-only",
            r#"component App
  state busy = false
  view
    scroll refreshing=busy height=200
      text "Feed"
"#,
        ),
    ] {
        let compiled = contract::compile(src).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let plan = exact_plan::Plan::decode(&compiled.encode()).unwrap();
        assert!(exact_core_link::plan_uses_refresh(&plan), "{name}");
        assert!(
            crate::build::CapturedInputs::for_plan(&plan, false, false, false, false)
                .is_some_and(|inputs| inputs.shown),
            "{name} must enable shown native input entry"
        );
        crate::admit::admit_ios_plan(&plan, repo_root, false)
            .unwrap_or_else(|e| panic!("admit_ios_plan refused {name}: {e:?}"));
    }

    for (name, src, expected_key) in [
        (
            "non-scroll-handler",
            r#"component App
  state busy = false
  action onRefresh
    busy = true
  view
    column refresh=onRefresh
      text "Not a scroll"
"#,
            "handlers.refresh-target",
        ),
        (
            "non-scroll-prop",
            r#"component App
  state busy = true
  view
    column refreshing=busy
      text "Not a scroll"
"#,
            "prop.refreshing-target",
        ),
    ] {
        let compiled = contract::compile(src).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let plan = exact_plan::Plan::decode(&compiled.encode()).unwrap();
        assert!(!exact_core_link::plan_uses_refresh(&plan), "{name}");
        let err = crate::admit::admit_ios_plan(&plan, repo_root, false)
            .expect_err(&format!("admit_ios_plan must refuse {name}"));
        assert!(
            err.iter()
                .any(|r| r.key.as_deref() == Some(expected_key) || r.message.contains(expected_key)),
            "{name}: expected `{expected_key}` refusal, got {err:?}"
        );
    }
}

#[test]
fn only_grouped_cards_link_the_row_separator_painter() {
    for (list, expected) in [("none", false), ("inset-grouped", true)] {
        let source = format!("component App:\n  view:\n    list listStyle=\"{list}\":\n      section:\n        row:\n          text \"Trail\"\n");
        let plan = contract::compile(&source).unwrap();
        let mut hooks = SwiftHooks {
            appearance: true,
            ..Default::default()
        };
        let mut sources = vec![];
        hooks.select_list_paint(&plan, false, &mut sources);
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(
            sources.iter().any(|p| p.ends_with("GroupedLines.swift")),
            expected
        );
        assert_eq!(out.contains("struct GroupedLines"), !expected);
        assert_eq!(out.contains("struct SidebarLists"), expected);
        assert!(!sources.iter().any(|p| p.ends_with("SidebarList.swift")));
        hooks.owner.inspector = true;
        hooks.window_host = true;
        hooks.route_split = true;
        hooks.chrome_badges = true;
        for images in [false, true] {
            hooks.images = images;
            sources.clear();
            out.clear();
            hooks.select_list_paint(&plan, false, &mut sources);
            hooks.emit(&mut out);
            assert_eq!(
                sources.iter().any(|p| p.ends_with("SidebarList.swift")),
                expected
            );
            assert!(!out.contains("struct SidebarLists"));
            assert_eq!(out.contains("func currentImageSource"), expected && !images);
        }
    }
}

// Dividers and sidebar disclosures must compile even when the scene has no image records.
#[cfg(target_os = "macos")]
#[test]
fn grouped_row_lines_compile_with_and_without_image_records() {
    let root = crate::root();
    let dir = tempfile::tempdir().unwrap();
    for images in [false, true] {
        let (header, scene) =
            crate::build::scene_headers::scene_headers(false, false, true, false, images, false);
        std::fs::write(dir.path().join("Scene.h"), header).unwrap();
        std::fs::write(dir.path().join("Scene.swift"), scene).unwrap();
        let mut links = String::from(
            r#"import UIKit
final class SessionView: UIView {
  let groupedLines = GroupedLines()
  var layers: [UInt32: CALayer] = [:]
  var views: [UInt32: UIView] = [:]
  var snapshot: Snapshot?
  var entryByNode: [UInt32: ExactSceneEntry] = [:]
  func style(_ id: UInt32) {}
  func chrome(_ id: UInt32) -> ExactSceneChrome? { nil }
  #if IMAGES
    func currentImageSource(_ snapshot: Snapshot, _ id: UInt32) -> String { "" }
  #endif
  func placement(_ id: UInt32) -> (UIView, CGRect)? { nil }
}
func suppressLayerActions(_ layer: CALayer) {}
"#,
        );
        let mut hooks = SwiftHooks {
            appearance: true,
            grouped_rows: true,
            route_split: true,
            window_host: true,
            chrome_badges: true,
            images,
            ..Default::default()
        };
        hooks.owner.inspector = true;
        hooks.emit_scroll_base(&mut links, "UIScrollView");
        assert_eq!(links.contains("ExactSceneImageSource"), images);
        std::fs::write(dir.path().join("Links.swift"), links).unwrap();
        let mut swiftc = std::process::Command::new("xcrun");
        swiftc
            .args(["--sdk", "iphonesimulator", "swiftc", "-typecheck"])
            .args(["-target", "arm64-apple-ios16.0-simulator", "-swift-version"])
            .args(["5", "-import-objc-header"])
            .arg(root.join("apple/include/Session.h"))
            .args(["-Xcc", "-I", "-Xcc"])
            .arg(dir.path());
        if images {
            swiftc.args(["-Xcc", "-DIMAGES", "-D", "IMAGES"]);
        }
        let out = swiftc
            .arg(root.join("apple/scene/SceneReads.swift"))
            .arg(root.join("apple/swift/SidebarList.swift"))
            .args(["Snapshot", "GroupedLines"].map(|n| root.join(format!("apple/swift/{n}.swift"))))
            .args(["Scene.swift", "Links.swift"].map(|n| dir.path().join(n)))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "images={images}:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn scroll_position_reads_require_scroll_and_native_hints() {
    for scroll in [false, true] {
        for native_hints in [false, true] {
            let mut links = String::new();
            SwiftHooks {
                scroll,
                native_hints,
                ..SwiftHooks::default()
            }
            .emit(&mut links);
            let selected = scroll && native_hints;
            assert_eq!(links.contains("revision.scroll_positions"), selected);
            assert_eq!(links.matches("struct ScrollPositionWrites").count(), 1);
            assert_eq!(links.contains("ExactSceneScrollPosition"), selected);
        }
    }
}

#[test]
fn only_generated_grouped_deletes_claim_the_next_swipe() {
    let generated = include_str!("../../tests/gestures/delete-rows/app.contract");
    let authored = r#"component App:
  view:
    list listStyle="inset-grouped":
      section:
        scroll height=68 swipeContent="content" swipeTrailing="exact-swipe-delete" overflow-x="scroll" scroll-snap-type="x mandatory":
          row id="content":
            text "Breakfast"
          button "Archive" id="exact-swipe-delete"
"#;
    for (source, expected) in [(generated, true), (authored, false)] {
        let plan = contract::compile(source).unwrap();
        let plan = exact_plan::Plan::decode(&plan.encode()).unwrap();
        crate::admit::admit_ios_plan(&plan, &crate::root(), false).unwrap();
        let policies = exact_core_plan::presentation::resolve(&plan);
        let rows: Vec<_> = policies
            .iter()
            .filter(|(_, p)| p.grouped_edges & 1 != 0)
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1.grouped_edges & 16 != 0, expected);
        let mut hooks = SwiftHooks {
            appearance: true,
            snap: crate::selection::snap(&plan),
            ..Default::default()
        };
        let mut sources = vec![];
        hooks.select_list_paint(&plan, false, &mut sources);
        assert_eq!(
            sources.iter().any(|p| p.ends_with("DeleteDismissal.swift")),
            expected
        );
        let mut links = String::new();
        hooks.emit_scroll_base(&mut links, "UIScrollView");
        assert_eq!(links.contains("SceneScrollBase = DeleteScroll"), expected);
    }
}
