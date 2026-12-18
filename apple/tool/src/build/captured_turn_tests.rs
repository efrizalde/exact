use super::*;

fn emit(clock: bool, selection: LinkSelection) -> (String, String) {
    let (mut header, mut swift) = (String::new(), String::new());
    CapturedInputs { clock, shown: true }.emit(&mut header, &mut swift, selection);
    (header, swift)
}

fn drive_links((header, swift): &(String, String)) -> (bool, bool) {
    (
        header.lines().any(|line| line.contains("_drive(")),
        swift
            .lines()
            .any(|line| line.starts_with("let exact_session_drive = ")),
    )
}

#[test]
fn image_take_selects_paired_only_when_reports_selected() {
    for (reports, accessible, expected) in [
        (false, false, "exact_images_clock_shown_take"),
        (false, true, "exact_images_clock_shown_take_accessible"),
        (true, false, "exact_images_clock_shown_take_paired"),
        (
            true,
            true,
            "exact_images_clock_shown_take_accessible_paired",
        ),
    ] {
        let (_, swift) = emit(
            true,
            LinkSelection {
                reports,
                companion: true,
                accessible,
                ..Default::default()
            },
        );
        assert!(
            swift.contains(&format!("let exact_session_take = {expected}\n")),
            "reports={reports} accessible={accessible}: {swift}"
        );
    }
}

#[test]
fn captured_products_select_turn_record_inspection_only_outside_device_release() {
    for clock in [false, true] {
        for companion in [false, true] {
            for (simulator, development) in [(false, false), (true, false), (false, true)] {
                let selected = emit(
                    clock,
                    LinkSelection {
                        native: true,
                        reports: companion,
                        development,
                        inspect: simulator,
                        companion,
                        accessible: companion,
                        ..Default::default()
                    },
                );
                let (header, swift) = &selected;
                assert!(header.contains("_open(") && swift.contains("let exact_session_open = "));
                assert_eq!(header.contains("_deadline("), clock);
                assert_eq!(swift.contains("let exact_images_sizes = "), companion);
                let wanted = simulator || development;
                assert_eq!(swift.contains("let exact_session_keep_turns = "), wanted);
                assert_eq!(
                    drive_links(&selected),
                    (wanted, wanted),
                    "drive declaration and Swift binding: clock={clock}, companion={companion}, simulator={simulator}, development={development}"
                );
            }
        }
    }
}

#[test]
fn canvas_clock_links_do_not_emit_a_turn_record_reader() {
    use super::super::canvas::{self, CanvasProduct};

    for clock in [false, true] {
        let canvas = CanvasProduct {
            clock,
            ..Default::default()
        };
        let mut header = canvas::header();
        let mut swift = String::new();
        canvas.emit_clock(&mut header, &mut swift);
        assert!(header.contains("#define ExactCanvas"));
        assert_eq!(header.contains("exact_canvas_deadline("), clock);
        assert_eq!(swift.contains("let exact_session_deadline = "), clock);
        assert_eq!(drive_links(&(header, swift)), (false, false));
    }
}

#[test]
fn captured_navigation_products_link_window_and_in_app_abi_only_when_selected() {
    let links = |navigation, styled| {
        emit(
            true,
            LinkSelection {
                native: true,
                navigation,
                core_in_app: navigation,
                styled,
                ..Default::default()
            },
        )
    };
    let (plain_h, plain_s) = links(false, false);
    assert!(!plain_h.contains("take_window_intent"));
    assert!(!plain_h.contains("update_owner"));
    assert!(!plain_s.contains("exact_session_create_in_app"));

    let (nav_h, nav_s) = links(true, false);
    for sym in [
        "exact_session_target_id",
        "exact_session_set_modal_bounds",
        "exact_session_update_owner",
        "exact_session_update_owner_with_keyboard",
        "exact_session_update_controller",
        "exact_session_update_controller_regions",
        "exact_session_update_controller_chain",
        "exact_session_next_view_geometry",
        "exact_session_update_view_geometry",
        "exact_session_next_scroll_geometry",
        "exact_session_update_scroll_geometry",
        "exact_session_scroll_terms",
        "exact_session_scroll_padding",
        "exact_session_scroll_clearance",
        "exact_session_navigation_clearance",
        "exact_session_take_window_intent",
        "exact_session_sync_auth_fence",
        "exact_session_export_nav",
        "exact_session_restore_nav",
        "exact_session_create_in_app",
    ] {
        assert!(nav_s.contains(sym), "missing Swift alias {sym}");
    }
    assert!(nav_h.contains("exact_clock_shown_create_in_app("));
    assert!(nav_h.contains("exact_clock_shown_take_window_intent("));

    let (styled_h, styled_s) = links(true, true);
    assert!(styled_s.contains("exact_session_create_styled_in_app"));
    assert!(styled_h.contains("exact_clock_shown_create_styled_in_app("));
}
