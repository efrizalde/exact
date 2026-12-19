//! Run both painters on the same window and verify the published geometry.
use super::*;
#[cfg(feature = "gpu-fields")]
use exact_windows_editor::tsf::{Binding, FieldDevice, Motion};
use exact_windows_editor::{
    tsf::{Line, Store},
    Document, Field,
};

#[path = "../../../tests/field/window.rs"]
mod desktop;
#[path = "../../../tests/field/layout.rs"]
mod layout;
#[path = "../../../tests/field/readback.rs"]
mod readback;

const AREA: RECT = RECT {
    left: 10,
    top: 8,
    right: 416,
    bottom: 118,
};

fn sample(
    hwnd: HWND,
    store: &Store,
    line: &Line,
    dpi: u32,
) -> Result<(Option<RECT>, RECT, Vec<u32>)> {
    line.paint(store, AREA, dpi)?;
    read_field(hwnd, store)
}

fn read_field(hwnd: HWND, store: &Store) -> Result<(Option<RECT>, RECT, Vec<u32>)> {
    read_area(hwnd, store, AREA)
}

fn read_area(hwnd: HWND, store: &Store, area: RECT) -> Result<(Option<RECT>, RECT, Vec<u32>)> {
    let caret = store.owned_caret()?;
    let selection = store.selection_bounds()?;
    if caret.is_some() {
        unsafe { HideCaret(Some(hwnd))? };
    }
    let image = readback::pixels_across(hwnd, area, area.right - area.left)?;
    if caret.is_some() {
        unsafe { ShowCaret(Some(hwnd))? };
    }
    Ok((caret, selection, image))
}

#[cfg(feature = "gpu-fields")]
#[test]
#[ignore = "requires a signed-in Windows session with hardware Direct2D and TSF"]
fn seeded_device_field_preserves_selection_geometry_and_ink() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = desktop::window()?;
    let hwnd = window.0;
    let device = FieldDevice::default();
    let cpu = Line::interactive(hwnd)?;
    let gpu = device.line(hwnd)?;
    assert!(!device.active());
    let field = Field {
        session: 1,
        generation: 1,
        node: 2,
    };
    let doc = Document::new(field, 1, "🦊 a café אבג 東京\nDirectWrite").unwrap();
    let store = Store::multiline(hwnd, doc);
    let _binding = Binding::focus(&store)?;
    desktop::show(hwnd)?;
    let mut origin = POINT {
        x: AREA.left,
        y: AREA.top,
    };
    unsafe {
        ClientToScreen(hwnd, &mut origin).ok()?;
    }
    let width = AREA.right - AREA.left;
    for dpi in [96, 120, 144, 192] {
        store.navigate(Motion::Home, false)?;
        for phase in 0..3 {
            match phase {
                1 => store.navigate(Motion::SelectAll, false)?,
                2 => store.insert("🦊 a café אבג 東京\nDirectWrite!")?,
                _ => {}
            }
            let (caret, selection, expected) = sample(hwnd, &store, &cpu, dpi)?;
            let visible = store.visible_spans()?;
            let rows = store.span_rects(0..store.value()?.encode_utf16().count())?;
            let fox = store.span_rects(0..2)?;
            let [glyph] = fox.as_slice() else {
                panic!("expected one visible emoji")
            };
            let point = POINT {
                x: glyph.left + 1,
                y: (glyph.top + glyph.bottom) / 2,
            };
            let hit = store.span_at(point)?;
            let (cursor, bounds, actual) = sample(hwnd, &store, &gpu, dpi)?;
            assert!(device.active(), "field still uses software");
            assert_eq!(store.visible_spans()?, visible);
            assert_eq!(
                store.span_rects(0..store.value()?.encode_utf16().count())?,
                rows
            );
            assert_eq!(store.span_rects(0..2)?, fox);
            assert_eq!(store.span_at(point)?, hit);
            assert_eq!(cursor, caret);
            assert_eq!(bounds, selection);
            assert_eq!(caret.is_none(), phase == 1);
            assert!(expected.iter().any(|&p| p != 0xffffff));
            assert_eq!(expected.len(), actual.len());
            let mut largest = 0;
            let mut total = 0u64;
            for (i, (a, b)) in expected.iter().zip(&actual).enumerate() {
                let x = origin.x + i as i32 % width;
                let y = origin.y + i as i32 / width;
                // The antialiased edge of a layered color glyph can
                // accumulate additional rounding when composited.
                let emoji = (glyph.left..glyph.right).contains(&x)
                    && (glyph.top..glyph.bottom).contains(&y);
                for (l, r) in a.to_le_bytes().into_iter().zip(b.to_le_bytes()) {
                    let difference = l.abs_diff(r);
                    assert!(
                        difference <= if emoji { 16 } else { 12 },
                        "{x},{y}: {a:06x} {b:06x}"
                    );
                    largest = largest.max(difference);
                    total += u64::from(difference);
                }
            }
            println!("dpi {dpi} phase {phase} max {largest} total {total}");
            assert!(32 * total < expected.len() as u64);
        }
    }

    drop(_binding);
    let doc = Document::new(field, 2, &"👍👍🏾👍🏻❤️🎶🤝".repeat(400)).unwrap();
    let store = Store::multiline(hwnd, doc);
    store.enable_history();
    let _binding = Binding::focus(&store)?;
    gpu.paint_for_navigation(&store, AREA, 96, Motion::Home)?;
    let first = read_field(hwnd, &store)?;
    let narrow = RECT { right: 292, ..AREA };
    let resize = || -> Result<()> {
        store.invalidate_geometry();
        gpu.paint_for_navigation(&store, narrow, 96, Motion::Home)?;
        store.invalidate_geometry();
        Ok(())
    };
    resize()?;
    assert_eq!(gpu.draw_cost(&store, AREA, 96, 0)?, (0, true));
    assert!(read_field(hwnd, &store)? == first);

    // The replacement target can keep the layout but must paint its own bitmap.
    resize()?;
    device.display_changed();
    assert_eq!(gpu.draw_cost(&store, AREA, 96, 0)?, (0, false));
    assert!(device.active());
    assert!(read_field(hwnd, &store)? == first);
    Ok(())
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_long_markdown_keeps_fresh_pixels_across_a_fence() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = desktop::window()?;
    let hwnd = window.0;
    desktop::show(hwnd)?;
    for paragraph in [
        "Latin עברית كتب ".repeat(384),
        "Latin עברית كتب ".repeat(1024),
        "東京の電車と駅 ".repeat(512),
        "春🌱夏🌞秋🍁冬❄️".repeat(96),
    ] {
        check_fence(hwnd, "", &paragraph)?;
    }
    check_fence(hwnd, "~~~rust\nraw\n", &"Latin עברית كتب ".repeat(384))
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_hidden_markdown_waits_only_when_exposed() -> Result<()> {
    use exact_windows_editor::tsf::{Binding, Motion};
    use windows::Win32::UI::TextServices::TS_E_NOLAYOUT;

    let _desktop = isolated::enter()?;
    let window = desktop::window()?;
    let hwnd = window.0;
    desktop::show(hwnd)?;
    let field = Field {
        session: 1,
        generation: 1,
        node: 2,
    };
    let create =
        |text: &str| Store::multiline(hwnd, Document::new(field, 1, text).unwrap().with_markdown());
    let paragraph = "Latin עברית كتب ".repeat(4096);
    for (dpi, pitch) in [(96, 22), (120, 28), (144, 33), (192, 44)] {
        let hidden = RECT {
            bottom: AREA.top + pitch,
            ..AREA
        };
        let edge = RECT {
            bottom: hidden.bottom + 1,
            ..AREA
        };
        let visible = RECT {
            bottom: hidden.bottom + pitch,
            ..AREA
        };
        // Resize the field itself, then keep it fixed and move the
        // bottom of the page across the same row boundary.
        for crop in [false, true] {
            let field = |line: &Line, shown: RECT| {
                if crop {
                    let full = RECT {
                        bottom: visible.bottom + pitch / 2,
                        ..visible
                    };
                    line.set_vertical_clip(RECT { top: 0, ..full }, shown.bottom);
                    full
                } else {
                    shown
                }
            };
            let store = create(&format!("~~\r\n*Lake* {paragraph}"));
            let _binding = Binding::focus(&store)?;
            let line = Line::interactive(hwnd)?;
            store.select_span(2..2)?;
            line.paint_for_navigation(&store, field(&line, visible), dpi, Motion::Down)?;
            let (_, _, before) = read_area(hwnd, &store, visible)?;
            let compare = |area| -> Result<Vec<u32>> {
                let (caret, bounds, ink) = read_area(hwnd, &store, area)?;
                let value = store.value()?;
                let fresh = create(&value);
                fresh.select_span(store.selection())?;
                let reference = Line::new()?;
                reference.paint(&fresh, field(&reference, area), dpi)?;
                let (cursor, expected, pixels) = read_area(hwnd, &fresh, area)?;
                assert_eq!(caret, cursor);
                assert_eq!(bounds, expected);
                assert!(ink == pixels, "{dpi} DPI");
                assert_eq!(store.visible_spans()?, fresh.visible_spans()?);
                let at = 0..value.encode_utf16().count();
                assert_eq!(store.span_rects(at.clone())?, fresh.span_rects(at)?);
                Ok(ink)
            };
            // Editing the marker changes the next paragraph's style, but
            // none of its letters. Only the marker is visible now.
            store.insert("~")?;
            let clipped = field(&line, hidden);
            assert_eq!(line.draw(&store, clipped, dpi, 0)?, 1);
            compare(hidden)?;
            let one_more = field(&line, edge);
            assert_eq!(
                line.paint(&store, one_more, dpi).unwrap_err().code(),
                TS_E_NOLAYOUT
            );
            assert!(store.owned_caret()?.is_none());
            layout::finish(hwnd, &line, &store, one_more, dpi)?;
            compare(edge)?;
            assert_eq!(line.draw(&store, field(&line, visible), dpi, 0)?, 0);
            let after = compare(visible)?;
            let split = ((hidden.right - hidden.left) * pitch) as usize;
            assert!(
                before[split..] != after[split..],
                "stale code ink at {dpi} DPI"
            );
            // The new info string keeps the paragraph in code. Preserve
            // the matching layout across the next edit and reveal.
            store.insert("rust")?;
            let clipped = field(&line, hidden);
            assert_eq!(line.draw(&store, clipped, dpi, 0)?, 1);
            assert_eq!(line.draw(&store, field(&line, visible), dpi, 0)?, 0);
            compare(visible)?;
        }
    }
    Ok(())
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_page_clip_keeps_the_full_field_for_movement() -> Result<()> {
    use exact_windows_editor::tsf::{Binding, Motion};
    use windows::Win32::UI::TextServices::TS_E_NOLAYOUT;

    let _desktop = isolated::enter()?;
    let window = desktop::window()?;
    let hwnd = window.0;
    desktop::show(hwnd)?;
    let field = Field {
        session: 1,
        generation: 1,
        node: 2,
    };
    let text = format!("old\r\nabc\r\n{}", "i".repeat(4096));
    let create = || {
        let store = Store::multiline(hwnd, Document::new(field, 1, &text).unwrap());
        // Even the long paragraph fits on one visual line at this width.
        store.set_wrap_width(65536)?;
        store.select_span(6..6)?;
        store.reveal_span(6..6, true)?;
        Ok::<_, windows::core::Error>(store)
    };
    for (dpi, pitch) in [(96, 22), (120, 28), (144, 33), (192, 44)] {
        let shown = RECT {
            bottom: AREA.top + pitch,
            ..AREA
        };
        for extra in [pitch / 2, 0] {
            let area = RECT {
                bottom: shown.bottom + pitch + extra,
                ..AREA
            };
            let store = create()?;
            let _binding = Binding::focus(&store)?;
            let line = Line::interactive(hwnd)?;
            let reference = Line::new()?;
            for l in [&line, &reference] {
                l.set_vertical_clip(RECT { top: 0, ..area }, shown.bottom);
            }
            let drawn = line.draw(&store, area, dpi, 0);
            if extra > 0 {
                // The last row can leave a gap. Its height determines
                // how much of the first row must return at the top.
                assert_eq!(drawn.unwrap_err().code(), TS_E_NOLAYOUT);
                layout::finish(hwnd, &line, &store, area, dpi)?;
            } else {
                assert_eq!(drawn?, 2);
            }
            let prior = store.span_rects(0..3)?;
            assert_eq!(prior.is_empty(), extra == 0);
            let (caret, _, pixels) = read_area(hwnd, &store, shown)?;
            let fresh = create()?;
            reference.paint(&fresh, area, dpi)?;
            let (expected, _, ink) = read_area(hwnd, &fresh, shown)?;
            assert!(pixels == ink);
            assert_eq!(caret, expected);
            assert_eq!(store.visible_spans()?, fresh.visible_spans()?);
            assert_eq!(prior, fresh.span_rects(0..3)?);

            if extra == 0 {
                assert_eq!(
                    store.navigate(Motion::Down, false).unwrap_err().code(),
                    TS_E_NOLAYOUT
                );
                assert_eq!(store.selection(), 6..6);
                line.paint_for_navigation(&store, area, dpi, Motion::Down)?;
            }
            store.navigate(Motion::Down, false)?;
            fresh.navigate(Motion::Down, false)?;
            assert_eq!(store.selection(), fresh.selection());
            assert!(store.selection().start >= 10);
        }
    }
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_top_clip_keeps_the_visible_edit_in_place() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = desktop::window()?;
    let hwnd = window.0;
    desktop::show(hwnd)?;
    compare_top_clip(hwnd, || Ok((Line::interactive(hwnd)?, Line::new()?)))
}

fn compare_top_clip(hwnd: HWND, painters: impl Fn() -> Result<(Line, Line)>) -> Result<()> {
    use exact_windows_editor::tsf::{Binding, Motion};
    use windows::Win32::UI::TextServices::TS_E_NOLAYOUT;

    let field = Field {
        session: 1,
        generation: 1,
        node: 2,
    };
    let text = format!("{}\r\nabc", "i".repeat(4096));
    let at = text.len() - 2;
    let create = || {
        let store = Store::multiline(hwnd, Document::new(field, 1, &text).unwrap());
        store.set_wrap_width(65536)?;
        store.select_span(at..at)?;
        store.insert("Z")?;
        Ok::<_, windows::core::Error>(store)
    };
    for (dpi, pitch) in [(96, 22), (120, 28), (144, 33), (192, 44)] {
        for (extra, reveal) in [(pitch / 2, false), (0, true), (0, false)] {
            let area = RECT {
                bottom: AREA.top + 2 * pitch + extra,
                ..AREA
            };
            let store = create()?;
            let _binding = Binding::focus(&store)?;
            let (line, reference) = painters()?;
            let fresh = create()?;
            let clip = |height| {
                let shown = RECT {
                    top: area.bottom - height,
                    ..area
                };
                let child = RECT {
                    top: -shown.top,
                    bottom: height,
                    ..area
                };
                for painter in [&line, &reference] {
                    painter.set_vertical_clip(child, height);
                }
                shown
            };
            let compare = |shown| -> Result<()> {
                let (caret, bounds, pixels) = read_area(hwnd, &store, shown)?;
                // Force the reference to measure the preceding row even
                // when both painters use the interactive hardware target.
                reference.paint_for_navigation(&fresh, area, dpi, Motion::Up)?;
                let (expected, rect, ink) = read_area(hwnd, &fresh, shown)?;
                assert!(caret.is_some());
                assert_eq!(caret, expected);
                assert_eq!(bounds, rect);
                assert!(pixels == ink);
                assert_eq!(store.visible_spans()?, fresh.visible_spans()?);
                assert_eq!(store.span_rects(0..at)?, fresh.span_rects(0..at)?);
                Ok(())
            };
            let shown = clip(pitch);
            let drawn = line.draw(&store, area, dpi, 0);
            if extra > 0 {
                // One preceding line may leave a gap at the start. Measuring
                // it moves the edited line up by half a row.
                assert_eq!(drawn.unwrap_err().code(), TS_E_NOLAYOUT);
                layout::finish(hwnd, &line, &store, area, dpi)?;
            } else {
                assert_eq!(drawn?, 1);
            }
            compare(shown)?;
            if reveal {
                let edge = clip(pitch + 1);
                assert_eq!(
                    line.paint(&store, area, dpi).unwrap_err().code(),
                    TS_E_NOLAYOUT
                );
                assert!(store.owned_caret()?.is_none());
                layout::draw_at(hwnd, &line, &store, area, dpi)?;
                compare(edge)?;
            } else if extra == 0 {
                assert_eq!(
                    store.navigate(Motion::Up, false).unwrap_err().code(),
                    TS_E_NOLAYOUT
                );
                assert_eq!(store.selection(), at + 1..at + 1);
                line.paint_for_navigation(&store, area, dpi, Motion::Up)?;
            }
            store.navigate(Motion::Up, false)?;
            fresh.navigate(Motion::Up, false)?;
            assert_eq!(store.selection(), fresh.selection());
            assert!(store.selection().start < 4096);
        }

        // An explicit reveal keeps a reading position at the field's
        // first row. It must be known even when the page hides it.
        let store = create()?;
        store.select_span(0..0)?;
        store.reveal_span(at..at, false)?;
        let (line, _) = painters()?;
        let area = RECT {
            bottom: AREA.top + 2 * pitch,
            ..AREA
        };
        line.set_vertical_clip(
            RECT {
                top: -AREA.top - pitch,
                bottom: pitch,
                ..AREA
            },
            pitch,
        );
        assert_eq!(
            line.paint(&store, area, dpi).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        layout::finish(hwnd, &line, &store, area, dpi)?;
        assert_eq!(store.selection(), 0..0);
        assert_eq!(store.visible_spans()?, vec![at - 1..at + 3]);
    }
    Ok(())
}

#[cfg(feature = "markdown")]
fn check_fence(hwnd: HWND, prefix: &str, paragraph: &str) -> Result<()> {
    use exact_windows_editor::tsf::Binding;
    use windows::Win32::UI::TextServices::TS_E_NOLAYOUT;

    let field = Field {
        session: 1,
        generation: 1,
        node: 2,
    };
    let marker = prefix.len() + 2;
    let source = format!("{prefix}~~\n\n{paragraph}**bold** *italic* ~~gone עברית~~ 🦊");
    let end = source.encode_utf16().count();
    let create =
        |text: &str| Store::multiline(hwnd, Document::new(field, 1, text).unwrap().with_markdown());
    let store = create(&source);
    store.enable_history();
    let _binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    for dpi in [96, 120, 144, 192] {
        store.invalidate_layout();
        store.select_span(end..end)?;
        let request = || line.paint(&store, AREA, dpi);
        // Change an opening or closing fence with a layout in flight.
        // The paragraph text and wrap width do not change.
        for _ in 0..2 {
            assert_eq!(request().unwrap_err().code(), TS_E_NOLAYOUT);
        }
        store.select_span(marker..marker)?;
        store.insert("~")?;
        let compare = |at: usize| -> Result<()> {
            store.select_span(at..at)?;
            layout::draw_at(hwnd, &line, &store, AREA, dpi)?;
            let fresh = create(&store.value()?);
            let full = Line::new()?;
            // Read the first accepted paint before a second request
            // has a chance to replace stale ink.
            for selection in [None, Some(at - 13..at), Some(at..at)] {
                if let Some(range) = selection {
                    store.select_span(range)?;
                    request()?;
                }
                fresh.select_span(store.selection())?;
                let (caret, bounds, ink) = read_field(hwnd, &store)?;
                let (cursor, expected, pixels) = sample(hwnd, &fresh, &full, dpi)?;
                assert_eq!(caret, cursor);
                assert_eq!(bounds, expected);
                assert!(ink == pixels, "{dpi} DPI, caret at {at}");
                assert_eq!(store.visible_spans()?, fresh.visible_spans()?);
            }
            Ok(())
        };
        for inserted in [true, false, true] {
            let at = end + usize::from(inserted);
            compare(at)?;
            if inserted {
                assert!(store.undo()?);
            } else {
                assert!(store.redo()?);
            }
        }
        assert_eq!(store.value()?, source);
        store.select_span(end..end)?;
        store.insert("WX")?;
        compare(end + 2)?;
        // Scroll the strikethrough up as the last words wrap.
        let extra = " a walk by the river in the rain";
        store.insert(extra)?;
        compare(end + 2 + extra.len())?;
        store.select_span(end..end + 2 + extra.len())?;
        store.insert("")?;
        compare(end)?;
        assert_eq!(store.value()?, source);
    }
    Ok(())
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "measure local Markdown edits on a signed-in Windows desktop"]
fn seeded_markdown_edit_keeps_distant_styles_and_rebuilds_one_line() -> Result<()> {
    markdown_edit("*Report* on visits to the museum")
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "measure local Markdown edits on a signed-in Windows desktop"]
fn seeded_link_keeps_distant_markdown_edits_local() -> Result<()> {
    markdown_edit("*Report* on visits to the [museum](https://example.org)")
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "measure local Markdown edits on a signed-in Windows desktop"]
fn seeded_inline_code_keeps_distant_markdown_edits_local() -> Result<()> {
    markdown_edit("*Report* on visits to the `museum`")
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "measure local Markdown edits on a signed-in Windows desktop"]
fn seeded_fenced_code_keeps_markdown_edits_local() -> Result<()> {
    markdown_edit("~~~rust")
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "measure local Markdown edits on a signed-in Windows desktop"]
fn seeded_checklist_keeps_markdown_edits_local() -> Result<()> {
    markdown_edit("- [ ] *Report* on visits to the museum")
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "measure local Markdown edits on a signed-in Windows desktop"]
fn seeded_headings_keep_unfinished_markdown_edits_local() -> Result<()> {
    markdown_edit("## Museum visits")
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "measure local Markdown edits on a signed-in Windows desktop"]
fn seeded_indented_blanks_keep_unfinished_markdown_edits_local() -> Result<()> {
    markdown_edit("Status *pending")
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "measure local Markdown edits on a signed-in Windows desktop"]
fn seeded_quoted_blanks_keep_unfinished_markdown_edits_local() -> Result<()> {
    markdown_edit("> Status *pending")
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "measure local Markdown edits on a signed-in Windows desktop"]
fn seeded_inline_backticks_leave_markdown_headings_independent() -> Result<()> {
    markdown_edit("## Visiting ```the museum```")
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "measure local Markdown edits on a signed-in Windows desktop"]
fn seeded_edits_before_a_distant_fence_stay_local() -> Result<()> {
    markdown_edit("## Visit report")
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "measure local Markdown edits on a signed-in Windows desktop"]
fn seeded_closed_fences_keep_markdown_edits_local() -> Result<()> {
    markdown_edit("## Code examples")
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "measure local Markdown edits on a signed-in Windows desktop"]
fn seeded_table_edits_stay_in_their_row() -> Result<()> {
    markdown_edit("Report | Visits")
}

#[cfg(feature = "markdown")]
fn markdown_edit(first_row: &str) -> Result<()> {
    use exact_windows_editor::tsf::{Binding, Motion};
    use std::fmt::Write;

    let _desktop = isolated::enter()?;
    let window = desktop::window()?;
    let hwnd = window.0;
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            780,
            550,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
    }
    desktop::show(hwnd)?;
    let area = RECT {
        left: 14,
        top: 12,
        right: 718,
        bottom: 452,
    };
    let field = Field {
        session: 1,
        generation: 1,
        node: 2,
    };
    let mut source = String::with_capacity(1 << 20);
    writeln!(source, "{first_row:<58}00000").unwrap();
    let table = first_row.contains('|');
    let appendix = first_row == "## Visit report";
    let examples = first_row == "## Code examples";
    let sections = first_row.starts_with("## ");
    let indented = first_row.ends_with("Status *pending");
    let fenced = first_row.starts_with("~~~");
    let prefix = if first_row.starts_with("- [ ] ") {
        "- [ ] "
    } else if first_row.starts_with("> ") {
        "> "
    } else {
        ""
    };
    let row = if table {
        "*Report* | Visits".to_owned()
    } else {
        format!("{prefix}*Report* on visits to the museum")
    };
    for i in 1..16384 {
        // Leave an outline after the last example to check that parsing
        // can restart there even without a separating blank line.
        let sample = examples && i < 16384 - 128;
        if table && i == 1 {
            writeln!(source, "{:<63}", "--- | ---").unwrap();
            continue;
        }
        if (fenced && i == 16383)
            || (sample && i % 4 == 3)
            || (appendix && matches!(i, 16376 | 16383))
        {
            writeln!(source, "{:<63}", "~~~").unwrap();
            continue;
        }
        if indented && i % 8 == 7 {
            writeln!(source, "{prefix:62}\r").unwrap();
            continue;
        }
        let text = match i % 8 {
            0 | 4 if sample => &row,
            1 | 5 if sample => "~~~rust",
            2 | 6 if sample => "let name = 7;",
            6 if indented => first_row,
            0 if sections => first_row,
            7 if sections => "Status *pending",
            _ => &row,
        };
        writeln!(source, "{text:<58}{i:05}").unwrap();
    }
    assert_eq!(source.len(), 1 << 20);
    let edited = 8192 + usize::from(sections && !examples);
    let point = edited * 64 + prefix.len() + 2;
    let mut doc = Document::new(field, 1, &source).unwrap().with_markdown();
    doc.select(point..point).unwrap();
    let mut view = doc.markdown().unwrap();
    if table {
        assert_eq!(view.context(edited), 8192..8193);
    } else if examples {
        assert_eq!(view.context(16321), 16320..16328);
        assert_eq!(view.context(edited), 8192..8194);
    } else if sections || indented {
        assert_eq!(view.context(edited), 8192..8200);
    }
    let store = Store::multiline(hwnd, doc);
    store.enable_history();
    let _binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    let first = line.draw(&store, area, 96, 0)?;
    assert_eq!(first, 22);
    let pixels = || -> Result<_> {
        unsafe { HideCaret(Some(hwnd))? };
        let image = readback::pixels_across(hwnd, area, area.right - area.left);
        unsafe { ShowCaret(Some(hwnd))? };
        image
    };
    let before = pixels()?;
    let mut samples = Vec::new();
    for i in 0..220 {
        let start = Instant::now();
        store.navigate(Motion::Left, true)?;
        store.insert(if i % 2 == 0 { "X" } else { "R" })?;
        let rebuilt = line.draw(&store, area, 96, 0)?;
        unsafe { GdiFlush().ok()? };
        let elapsed = start.elapsed();
        assert_eq!(rebuilt, 1);
        let edit = store.take_edits();
        assert_eq!(edit.len(), 1);
        assert_eq!(edit[0].replaced, point - 1..point);
        if i == 0 {
            assert!(pixels()? != before);
        }
        if i >= 20 {
            samples.push(elapsed);
        }
    }
    samples.sort_unstable();
    println!(
        "Markdown edit through flush, n=200 p50={:?} p95={:?} max={:?}",
        samples[99], samples[189], samples[199]
    );
    assert!(before == pixels()?);
    store.invalidate_layout();
    assert_eq!(line.draw(&store, area, 96, 0)?, first);
    assert!(before == pixels()?);
    let runs = view.line(edited);
    if fenced {
        assert_eq!(view.context(edited), 8192..8193);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].range, 0..63);
        assert_eq!(runs[0].rgba, 0x126553ff);
    } else {
        assert!(view.context(edited).len() <= 64);
        let start = prefix.len() + 1;
        assert_eq!(
            runs.iter().find(|s| s.italic).unwrap().range,
            start..start + 6
        );
    }
    Ok(())
}

#[cfg(feature = "gpu-fields")]
#[test]
#[ignore = "time local editing in an optimized build on a signed-in Windows session"]
fn paired_field_copy_cost() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = desktop::window()?;
    let hwnd = window.0;
    let device = FieldDevice::default();
    let painters = [Line::interactive(hwnd)?, device.line(hwnd)?];
    let field = Field {
        session: 1,
        generation: 1,
        node: 2,
    };
    desktop::show(hwnd)?;
    for (name, prefix, area) in [
        ("line", String::new(), RECT { bottom: 46, ..AREA }),
        (
            "note",
            "🦊 Helsinki 東京 אבג 🌍 café 012345\n".repeat(4),
            AREA,
        ),
    ] {
        let start = prefix.encode_utf16().count();
        let store = Store::open(
            hwnd,
            Document::new(field, 1, &prefix).unwrap(),
            start != 0,
            None,
        );
        let binding = Binding::focus(&store)?;
        let mut end = start;
        let mut samples = [Vec::new(), Vec::new()];
        for pass in 0..4 {
            for index in [pass % 2, 1 - pass % 2] {
                let line = &painters[index];
                for n in 0..30 {
                    for ch in ['a', 'é', '東', '🦊'] {
                        store.select_span(start..end)?;
                        let mut buf = [0; 2];
                        let units = ch.encode_utf16(&mut buf);
                        let clock = Instant::now();
                        for &unit in units.iter() {
                            binding.character(unit)?;
                        }
                        line.paint(&store, area, 96)?;
                        let elapsed = clock.elapsed();
                        end = start + units.len();
                        let edits = store.take_edits();
                        assert_eq!(edits.len(), 1);
                        assert_eq!(edits[0].inserted, ch.to_string());
                        if n >= 5 {
                            samples[index].push(elapsed);
                        }
                    }
                }
                if index == 1 {
                    assert!(device.active());
                }
            }
        }
        for (mode, mut times) in ["software", "hardware"].into_iter().zip(samples) {
            times.sort_unstable();
            assert_eq!(times.len(), 400);
            println!(
                "{name} {mode} n=400 p50={:?} p95={:?} max={:?}",
                times[199], times[379], times[399]
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a signed-in Windows desktop for field pixels"]
fn seeded_tail_repaint_matches_a_fresh_field() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = desktop::window()?;
    let hwnd = window.0;
    desktop::show(hwnd)?;
    compare_edits(hwnd, Line::interactive(hwnd)?, Line::new()?)
}

#[cfg(feature = "gpu-fields")]
#[test]
#[ignore = "requires a signed-in Windows session with hardware Direct2D"]
fn seeded_hardware_repaint_matches_a_fresh_field() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = desktop::window()?;
    let hwnd = window.0;
    desktop::show(hwnd)?;
    let device = FieldDevice::default();
    compare_top_clip(hwnd, || Ok((device.line(hwnd)?, device.line(hwnd)?)))?;
    assert!(device.active());
    compare_returns(hwnd, &device.line(hwnd)?)?;
    assert!(device.active());
    compare_edits(hwnd, device.line(hwnd)?, device.line(hwnd)?)?;
    assert!(device.active());
    Ok(())
}

#[test]
#[ignore = "run alone on a Windows desktop with TSF"]
fn seeded_reverse_scroll_reuses_wrapped_color_text() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = desktop::window()?;
    let hwnd = window.0;
    desktop::show(hwnd)?;
    compare_returns(hwnd, &Line::interactive(hwnd)?)
}

fn compare_returns(hwnd: HWND, line: &Line) -> Result<()> {
    use exact_windows_editor::tsf::Motion;

    let field = Field {
        session: 1,
        generation: 1,
        node: 2,
    };
    for copies in [55, 450] {
        let text = "불🔥떡🍡호랑이🐯콩🌱".repeat(copies);
        for dpi in [96, 120, 144, 192] {
            let store = Store::multiline(hwnd, Document::new(field, 1, &text).unwrap());
            store.enable_history();
            let picture = || -> Result<_> {
                let spans = store.visible_spans()?;
                let row = store.span_rects(spans[0].clone())?[0];
                let hit = store.span_at(POINT {
                    x: row.left + 2,
                    y: row.top + 2,
                })?;
                Ok((spans, row, hit, read_field(hwnd, &store)?))
            };
            let scroll = |step| line.draw_cost(&store, AREA, dpi, step);
            line.paint_for_navigation(&store, AREA, dpi, Motion::Home)?;
            let first = picture()?;
            assert_eq!(scroll(1)?, (0, false));
            let second = picture()?;
            assert_ne!(second.0, first.0);
            assert_eq!(scroll(1)?, (0, false));
            assert_ne!(store.visible_spans()?, second.0);
            for expected in [&second, &first] {
                assert_eq!(scroll(-1)?, (0, true), "{copies} copies at {dpi} DPI");
                assert!(&picture()? == expected);
            }

            // An undo view takes priority over a scroll position.
            store.insert("X")?;
            line.paint_for_navigation(&store, AREA, dpi, Motion::Home)?;
            let edited = picture()?;
            assert!(edited != first);
            assert_eq!(scroll(1)?, (0, false));
            assert_eq!(scroll(-1)?, (0, true));
            assert!(picture()? == edited);

            // With two undo groups there is no space left for a scroll.
            store.insert("Y")?;
            line.paint_for_navigation(&store, AREA, dpi, Motion::Home)?;
            assert_eq!(scroll(1)?, (0, false));
            assert_eq!(scroll(-1)?, (0, false));
            for expected in [&edited, &first] {
                assert!(store.undo()?);
                assert_eq!(scroll(0)?, (0, true));
                assert!(&picture()? == expected);
            }
        }
    }
    Ok(())
}

fn compare_text_sizes(hwnd: HWND, line: &Line, full: &Line) -> Result<()> {
    let field = Field {
        session: 4,
        generation: 1,
        node: 1,
    };
    let text = "One two three four five six seven eight";
    for wrap in [true, false] {
        let document = || Document::new(field, 1, text).unwrap();
        let store = Store::open(hwnd, document(), wrap, None);
        store.enable_history();
        store.select_span(0..0)?;
        store.insert("A")?;
        sample(hwnd, &store, line, 96)?;
        for (dpi, scale) in [(96, 2.), (96, 2.25), (192, 1.5), (96, 1.)] {
            if wrap {
                store.set_wrap_width((AREA.right - AREA.left) * 96 / dpi as i32)?;
            }
            store.set_text_scale(scale)?;
            assert!(store.selection_bounds().is_err());
            assert!(store.undo()?);
            // The reference fits to the physical clip, without an authored
            // wrap width. Only its font and line metrics should grow.
            let reference = Store::open(hwnd, document(), wrap, None);
            let effective = (dpi as f32 * scale) as u32;
            for range in [0..0, 0..5] {
                store.select_span(range.clone())?;
                reference.select_span(range)?;
                let (caret, bounds, image) = sample(hwnd, &store, line, dpi)?;
                let (cursor, expected, ink) = sample(hwnd, &reference, full, effective)?;
                assert_eq!(caret, cursor);
                assert_eq!(bounds, expected);
                assert!(image == ink, "field pixels at {dpi} DPI, scale {scale}");
                let rows = store.span_rects(0..text.len())?;
                assert_eq!(rows, reference.span_rects(0..text.len())?);
                if wrap && dpi == 96 {
                    assert_eq!(rows.len() > 1, scale > 1.);
                }
                let point = POINT {
                    x: rows[0].left + 13,
                    y: rows[0].top + 8,
                };
                assert_eq!(store.span_at(point)?, reference.span_at(point)?);
                store.set_text_scale(scale)?;
                assert_eq!(store.selection_bounds()?, bounds);
            }
            assert!(store.redo()?);
            sample(hwnd, &store, line, dpi)?;
            assert_eq!(store.selection(), 1..1);
        }
    }
    Ok(())
}

fn compare_edits(hwnd: HWND, line: Line, full: Line) -> Result<()> {
    compare_text_sizes(hwnd, &line, &full)?;
    compare_selections(hwnd, &line, &full)?;
    let mixed = "👍👍🏾👍🏻❤️🎶🤝 אבג e\u{301}\u{323} 👩🏾‍🔬 불🔥떡🍡 ".repeat(15);
    compare_scroll(hwnd, &line, &full, AREA, &mixed)?;
    // A three-row turn can expose ink from both neighbouring rows.
    let area = RECT {
        right: 399,
        bottom: 123,
        ..AREA
    };
    let notes: String = (1..=24)
        .map(|n| format!("{n} 불🔥떡🍡호랑이🐯콩🌱 👩🏾‍🔬 e\u{301} "))
        .collect();
    compare_scroll(hwnd, &line, &full, area, &notes)?;
    let end = [
        "a",
        "a\u{301}\u{302}\u{303}\u{304}",
        "🦊",
        "👨‍👩‍👧‍👦",
        "שלום",
        "",
        "A long line that will wrap when the window becomes narrow",
        "e",
    ];
    // Keep a long run underneath the edit. Its origin can fall outside
    // the dirty columns even when its ink crosses both edges.
    let middle = [
        "🦊 Bogotá 東京 abc",
        "🦊 Bogotá 東京 abd",
        "🦊 Bogotá 東京 שלום",
        "🦊 Bogotá 東京 שלום!",
        "🦊 Bogotá 東京 e\u{301}",
    ];
    // A replacement near the top can leave the remaining wraps in place.
    let wrapped = " 👩🏾‍🔬 e\u{301} אב 🦊 12 z ".repeat(32);
    let joined = " 👩🏾‍🔬 e\u{301} 12 z ".repeat(45);
    let colors = "👍👍🏾👍🏻❤️🎶🤝".repeat(14);
    let changes = &["1", "2", "東", "🦊", ""][..];
    let scrolled = "Trail ".repeat(70);
    for (wrap, head, edits, after) in [
        (false, "🦊 A 👩🏾‍🔬 ", changes, ""),
        (false, "A ", changes, " 🦊 e\u{301} אבג"),
        (false, "✈️ 東京 ⛵ ⛺ 🏔️ Bogotá 🌎 Oslo 🐾 ", changes, ""),
        (true, "⚽ ✈️ ", changes, " e\u{301} ☀️"),
        (true, "👩🏾‍🔬 a 🦊 ", changes, " e\u{301} אבג"),
        (true, "Paris ", changes, joined.as_str()),
        (true, "👍", changes, colors.as_str()),
        (true, "Paris ", changes, wrapped.as_str()),
        (true, scrolled.as_str(), &["1", "2", "3"][..], "\nNext"),
        (
            true,
            "Plan ",
            &end[..],
            "\ne\u{301}\u{302}\u{303}\u{304} 東京 👍🏾\n英🇬🇧日🇯🇵韓🇰🇷米🇺🇸",
        ),
        (
            true,
            "🦊 Bogotá 東京 אבג 🌍\nاَلْعَرَبِيَّةُ が\ny\u{323}\u{331}\u{332} fox 🦊\n",
            &end[..],
            "",
        ),
        (
            true,
            "note\n",
            &middle[..],
            "\nWalking across the entire field now",
        ),
    ] {
        let field = Field {
            session: 4,
            generation: 1,
            node: 1,
        };
        let offset = head.encode_utf16().count();
        let document = Document::new(field, 1, &format!("{head}{after}")).unwrap();
        let store = Store::open(hwnd, document, wrap, None);
        let mut end = offset;
        for dpi in [96, 120, 144, 192, 96] {
            for &tail in edits {
                store.select_span(offset..end)?;
                store.insert(tail)?;
                end = offset + tail.encode_utf16().count();
                let text = store.value()?;
                assert_eq!(text, format!("{head}{tail}{after}"));
                let mut document = Document::new(field, 1, &text).unwrap();
                document.select(end..end).unwrap();
                let reference = Store::open(hwnd, document, wrap, None);
                let (caret, bounds, actual) = sample(hwnd, &store, &line, dpi)?;
                let (cursor, selection, expected) = sample(hwnd, &reference, &full, dpi)?;
                assert_eq!(caret, cursor);
                assert_eq!(bounds, selection);
                assert_eq!(store.visible_spans()?, reference.visible_spans()?);
                assert_eq!(actual.len(), expected.len());
                if let Some(i) = actual.iter().zip(&expected).position(|(a, b)| a != b) {
                    panic!(
                        "stale ink at {i} with {tail:?} at {dpi} dpi {:#x} vs {:#x}",
                        actual[i], expected[i]
                    );
                }
            }
        }
    }
    // Leave enough room between the exposed row and the edit for two clips.
    unsafe { MoveWindow(hwnd, 40, 40, 540, 360, false)? };
    let tall = RECT {
        bottom: 228,
        ..AREA
    };
    compare_scroll(hwnd, &line, &full, tall, &mixed)?;
    compare_scroll(hwnd, &line, &full, tall, &"英🇬🇧日🇯🇵韓🇰🇷米🇺🇸".repeat(40))
}

// The reference starts with a fresh view at each step, even on hardware.
fn compare_selections(hwnd: HWND, line: &Line, full: &Line) -> Result<()> {
    let field = Field {
        session: 1,
        generation: 1,
        node: 2,
    };
    let phrase = "🦊 אבג e\u{301} 東京 불🔥떡🍡호랑이🐯콩🌱 ";
    let step = phrase.encode_utf16().count();
    let text = phrase.repeat(15);
    let end = text.encode_utf16().count();
    let wrapped = [
        end..end,
        end - 1..end,
        end - 4..end,
        end - 3..end,
        end - step..end,
        end - 6..end,
        0..end,
        0..3,
        0..2,
        2..2,
        0..2,
        0..7,
        3..7,
        end - 3..end,
    ];
    // Shrink across the bidi boundary, collapse, then reverse at the same anchor.
    let short = [5..5, 3..5, 0..5, 2..5, 5..5, 5..6, 5..10, 5..7, 5..5, 0..5];
    for (text, wrap, ranges) in [
        ("🦊 a אב e\u{301} Z", false, &short[..]),
        (text.as_str(), true, &wrapped[..]),
    ] {
        let open = || Store::open(hwnd, Document::new(field, 1, text).unwrap(), wrap, None);
        let store = open();
        for dpi in [96, 120, 144, 192] {
            let mut previous = None;
            for range in ranges {
                let reference = open();
                store.select_span(range.clone())?;
                reference.select_span(range.clone())?;
                let actual = sample(hwnd, &store, line, dpi)?;
                let expected = sample(hwnd, &reference, full, dpi)?;
                assert!(actual == expected, "stale selection {range:?} at {dpi} DPI");
                if let Some(last) = previous {
                    assert!(actual.2 != last, "unchanged ink at {range:?}");
                }
                previous = Some(actual.2);
            }
        }
    }
    Ok(())
}

fn compare_scroll(hwnd: HWND, line: &Line, full: &Line, area: RECT, text: &str) -> Result<()> {
    use exact_windows_editor::tsf::Contrast;

    let field = Field {
        session: 2,
        generation: 1,
        node: 3,
    };
    let open = || Store::multiline(hwnd, Document::new(field, 1, text).unwrap());
    for dpi in [96, 120, 144, 192] {
        let store = open();
        let reference = open();
        let compare = |turn| -> Result<()> {
            // Force a fresh bitmap on the reference while keeping its scroll position.
            full.set_contrast(Some(Contrast {
                paper: COLORREF(0),
                text: COLORREF(0xffffff),
            }));
            full.set_contrast(None);
            line.draw(&store, area, dpi, turn)?;
            let actual = read_area(hwnd, &store, area)?;
            full.draw(&reference, area, dpi, turn)?;
            let expected = read_area(hwnd, &reference, area)?;
            assert!(
                actual == expected,
                "scroll by {turn} at {dpi} DPI in {area:?}"
            );
            assert_eq!(store.visible_spans()?, reference.visible_spans()?);
            Ok(())
        };
        compare(0)?;
        let start = store.visible_spans()?;
        compare(1)?;
        assert_ne!(store.visible_spans()?, start);
        for turn in [1, -1, -1, 3, -3] {
            compare(turn)?;
        }
        assert_eq!(store.visible_spans()?, start);
        let end = text.encode_utf16().count();
        for s in [&store, &reference] {
            s.select_span(end..end)?;
        }
        compare(0)?;
        for tail in ["W", "WX", " a few more words that wrap to the next row", ""] {
            for s in [&store, &reference] {
                s.select_span(end..s.value()?.encode_utf16().count())?;
                s.insert(tail)?;
            }
            compare(0)?;
        }
    }
    Ok(())
}
