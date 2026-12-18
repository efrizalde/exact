use super::*;

#[test]
fn seeded_wheel_waits_for_rows_and_ignores_surface_input() {
    use gdk::ScrollUnit::{Surface, Wheel};
    let active = [(Surface, false), (Wheel, false)];
    assert!(wheel_step(0, active.into_iter()));
    assert!(!wheel_step(
        0,
        [(Wheel, true), (Surface, false)].into_iter()
    ));
    assert!(!wheel_step(0, std::iter::empty()));
    assert!(!wheel_step(1, active.into_iter()));
    assert!(!wheel_step(-1, active.into_iter()));
}

#[test]
fn seeded_button_fill_keeps_theme_motion_off_authored_colors() {
    let mut css = String::new();
    push_fill(&mut css, Kind::Pressable, 0x1262bbff);
    assert_eq!(css, "background: #1262bbff; transition: none;");
    css.clear();
    push_fill(&mut css, Kind::Button, 0x1262bbff);
    assert_eq!(css, "background: #1262bbff;");
}

#[test]
fn seeded_secret_and_literal_fields_override_word_completion() {
    let mut meta = exact_core_engine::TerminalNodeMeta {
        preferences: Some(Box::new(exact_core_engine::FieldPreferences {
            autocorrect: Some("on".into()),
            spellcheck: Some(true),
            ..Default::default()
        })),
        ..Default::default()
    };
    assert_eq!(
        field_hints(&meta).1,
        InputHints::SPELLCHECK | InputHints::WORD_COMPLETION
    );
    meta.preferences.as_mut().unwrap().text_replacement = Some(false);
    assert_eq!(field_hints(&meta).1, InputHints::SPELLCHECK);
    meta.preferences.as_mut().unwrap().text_replacement = None;
    meta.secure = true;
    assert_eq!(
        field_hints(&meta),
        (
            InputPurpose::Password,
            InputHints::PRIVATE | InputHints::NO_SPELLCHECK
        )
    );
}

#[test]
fn seeded_activation_only_advances_a_pending_frame_source() {
    use glib::{source::timeout_source_new, ControlFlow, Priority};
    use std::time::Duration;
    for (name, priority, remaining, advance) in [
        (Some("[gtk] gdk_frame_clock_paint_idle"), 120, 16000, true),
        (Some("[gtk] gdk_frame_clock_flush_idle"), 1, 8000, true),
        (Some("[gtk] gdk_frame_clock_flush_idle"), 120, 8000, false),
        (Some("other work"), 120, 16000, false),
        (None, 120, 16000, false),
        (Some("[gtk] gdk_frame_clock_paint_idle"), 120, -1, false),
        (Some("[gtk] gdk_frame_clock_paint_idle"), 120, 0, false),
        (Some("[gtk] gdk_frame_clock_paint_idle"), 120, 34000, false),
    ] {
        let source = timeout_source_new(
            Duration::from_secs(1),
            name,
            Priority::from(priority),
            || ControlFlow::Break,
        );
        let old = source.ready_time();
        advance_frame(&source, old - remaining, 16667);
        assert_eq!(
            source.ready_time(),
            if advance { 0 } else { old },
            "{name:?} {priority} {remaining}"
        );
    }
}

#[test]
fn seeded_activation_accepts_one_idle_period_after_a_fast_refresh() {
    use glib::{source::timeout_source_new, ControlFlow, Priority};
    use std::time::Duration;
    for (interval, remaining, advance) in [
        (8333, 21428, true),
        (8333, 25000, true),
        (8333, 25001, false),
        (4167, 20835, false),
        (16667, 33335, false),
        (20000, 40000, true),
        (0, 1, false),
        (-1, 1, false),
    ] {
        let source = timeout_source_new(
            Duration::from_secs(1),
            Some("[gtk] gdk_frame_clock_paint_idle"),
            Priority::from(120),
            || ControlFlow::Break,
        );
        let old = source.ready_time();
        advance_frame(&source, old - remaining, interval);
        assert_eq!(
            source.ready_time(),
            if advance { 0 } else { old },
            "{interval} {remaining}"
        );
    }
}
