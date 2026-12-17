//! The UIKit consumer of windowed lists' placement requests (LLP 1172.002.001),
//! linked only into a product with a windowed list (P9).
use super::*;

/// Concrete overloads that outrank the no-op stubs in the applier and the reports.
pub(super) const HOOKS: &str = "\
@MainActor @inline(__always) func enableListPlacement(_ session: UnsafeMutableRawPointer) { let scale = UITraitCollection.current.displayScale; exact_session_place_lists(session, scale > 0 ? 1 / Double(scale) : 0) }
@MainActor @inline(__always) func noteListPlacementsHook(_ view: SessionView, _ revision: Revision) { view.noteListPlacements(revision.presented) }
@MainActor @inline(__always) func applyListPlacementsHook(_ view: SessionView) { view.applyListPlacements() }
@MainActor @inline(__always) func beginListGestureHook(_ view: SessionView, _ scroll: UIScrollView) { view.beginListGesture(scroll) }
@MainActor @inline(__always) func resumeListPlacementsHook(_ view: SessionView, _ scroll: UIScrollView) { view.resumeListPlacements(scroll) }
";

/// A per-app captured session can answer a placement request.
pub(super) fn select(
    plan: &exact_plan::Plan,
    captured: bool,
    resident: bool,
    sources: &mut Vec<PathBuf>,
) -> crate::Result<bool> {
    if !captured || resident {
        if let Some((key, message)) = exact_apple_stamp::classify::unlinked_list_placement(plan) {
            return Err(format!("{key}: {message}").into());
        }
        return Ok(false);
    }
    let selected = exact_core_plan::lists::places(plan);
    if selected {
        sources.push(root().join("apple/list-placement/ListPlacement.swift"));
    }
    Ok(selected)
}

/// The shared session enables placement. Only the publisher can resolve the
/// revision a gesture or placement answer refers to.
pub(super) fn emit(
    inputs: CapturedInputs,
    companion: bool,
    header: &mut String,
    swift: &mut String,
) {
    let prefix = inputs.prefix();
    let publisher = if companion {
        inputs.image_prefix()
    } else {
        prefix
    };
    *header += &format!(
        "bool {publisher}placed(void *, uint64_t, uint32_t, const ExactSceneTarget *, uint32_t, uint32_t, uint32_t, double, double, bool);\nvoid {prefix}place_lists(void *, double);\n"
    );
    *swift += &format!(
        "let exact_session_placed = {publisher}placed\nlet exact_session_place_lists = {prefix}place_lists\n"
    );
    *swift += HOOKS;
}

#[cfg(test)]
mod tests {
    fn source(list: &str) -> String {
        format!(
            "component App\n  view\n    list virtualized=true listStyle=\"none\" height=200 {list}\n      for i in range(40) key=i\n        row height=40\n          text `Row ${{i}}`\n"
        )
    }

    fn plan(list: &str) -> exact_plan::Plan {
        contract::compile(&source(list)).unwrap()
    }

    #[test]
    fn windowed_lists_link_the_native_consumer_for_anchor_and_end_placement() {
        let eager = source("").replace("virtualized=true", "virtualized=false");
        let hello = include_str!("../../../../apps/hello/app.contract");
        for (plan, places) in [
            (plan(""), true),
            (plan("scrollFollowEnd=true"), true),
            (plan("scroll-start=\"end\""), true),
            (contract::compile(&eager).unwrap(), false),
            (contract::compile(hello).unwrap(), false),
        ] {
            let mut sources = Vec::new();
            let selected = super::select(&plan, true, false, &mut sources).unwrap();
            assert_eq!(selected, places);
            assert_eq!(
                sources
                    .iter()
                    .any(|s| s.ends_with("apple/list-placement/ListPlacement.swift")),
                places
            );
            assert_eq!(crate::selection::native_hints(&plan), places);
        }
    }

    #[test]
    fn an_image_list_opens_at_the_end_with_its_own_publisher() {
        let source = include_str!("../../../images/tests/scroll/placement.contract");
        let plan = contract::compile(source).unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("app.contract"), source).unwrap();
        std::fs::write(
            dir.path().join("app.json"),
            r#"{"app":{"id":"com.example.feed","name":"Feed"}}"#,
        )
        .unwrap();
        crate::admit_ios_plan(&plan, dir.path(), false).unwrap();
        let companion = crate::selection::native(&plan, "Image");
        let reports = crate::selection::reports(&plan);
        let native = crate::selection::native_hints(&plan);
        assert!(companion && reports && native);
        let inputs = super::CapturedInputs::for_plan(&plan, false, reports, companion, false);
        let mut sources = Vec::new();
        assert!(super::select(&plan, inputs.is_some(), false, &mut sources).unwrap());
        assert!(sources[0].ends_with("apple/list-placement/ListPlacement.swift"));
        let (header, swift) = super::scene_headers(false, false, native, true, companion, false);
        assert!(header.contains("ExactSceneScrollPlacement"));
        assert!(swift.contains("case `scrollplacement`"));
        let (mut header, mut swift) = super::images::image_api(false).unwrap();
        super::emit(inputs.unwrap(), companion, &mut header, &mut swift);
        assert!(header.contains("bool exact_images_clock_shown_placed("));
        assert!(swift.contains("let exact_snapshot_row = exact_images_snapshot_row\n"));
        assert!(swift.contains("let exact_session_placed = exact_images_clock_shown_placed\n"));
        assert!(swift.contains("let exact_session_place_lists = exact_clock_shown_place_lists\n"));
    }

    #[test]
    fn a_product_without_the_consumer_refuses_a_list_that_starts_at_its_end() {
        let end = plan("scroll-start=\"end\"");
        let follow = plan("scrollFollowEnd=true");
        for (captured, resident) in [(true, true), (false, false)] {
            let mut sources = Vec::new();
            let refused = super::select(&end, captured, resident, &mut sources).unwrap_err();
            assert!(
                refused.to_string().contains("list.window-policy"),
                "{refused}"
            );
            assert!(!super::select(&follow, captured, resident, &mut sources).unwrap());
            assert!(sources.is_empty());
        }
    }

    #[test]
    fn resident_and_origin_lists_can_follow_but_cannot_open_at_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        std::fs::write(
            app.join("app.json"),
            r#"{"app":{"id":"com.example.list","name":"List"}}"#,
        )
        .unwrap();
        for (attr, end) in [
            ("scrollFollowEnd=true", false),
            ("scroll-start=\"end\"", true),
        ] {
            std::fs::write(app.join("app.contract"), source(attr)).unwrap();
            let resident = super::super::resident::Resident::preflight("list", app);
            let origin = crate::admit_ios_plan(&plan(attr), app, true);
            if end {
                let error = resident.unwrap_err();
                assert!(error.to_string().contains("scroll-start"), "{error}");
                assert!(origin
                    .unwrap_err()
                    .iter()
                    .any(|r| r.key.as_deref() == Some("list.window-policy")));
            } else {
                resident.unwrap();
                origin.unwrap();
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn seeded_late_gesture_callbacks_cannot_move_a_recycled_list() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("main.swift");
        let harness = include_str!("../../tests/list/Placement.swift");
        let hooks = super::HOOKS
            .lines()
            .filter(|line| line.contains("Hook("))
            .collect::<Vec<_>>()
            .join("\n");
        let host =
            include_str!("../../../list-placement/ListPlacement.swift").replace("import UIKit", "");
        std::fs::write(&script, format!("{harness}\n{hooks}\n{host}")).unwrap();
        let output = std::process::Command::new("xcrun")
            .args(["swift", "-swift-version", "6", "-warnings-as-errors"])
            .arg(script)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn the_hooks_call_the_captured_entries() {
        let (mut header, mut swift) = (String::new(), String::new());
        let inputs = super::CapturedInputs {
            clock: true,
            shown: true,
        };
        super::emit(inputs, false, &mut header, &mut swift);
        assert!(header.contains("bool exact_clock_shown_placed(void *, uint64_t, uint32_t, const ExactSceneTarget *, uint32_t, uint32_t, uint32_t, double, double, bool);"));
        assert!(swift.contains("let exact_session_place_lists = exact_clock_shown_place_lists\n"));
        assert!(swift.contains(
            "func applyListPlacementsHook(_ view: SessionView) { view.applyListPlacements() }"
        ));
    }
}
