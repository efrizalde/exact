#![cfg(windows)]
#[path = "field/window.rs"]
mod desktop;
#[path = "field/geometry.rs"]
mod geometry;
use desktop::{show, window};
use exact_windows_editor::{
    tsf::{Binding, Decoration, Line, Motion, Store},
    Document, Field,
};
use geometry::query;
use windows::{
    core::Result,
    Win32::{Foundation::*, UI::TextServices::*},
};

const FIELD: Field = Field {
    session: 2,
    generation: 1,
    node: 5,
};
const RECTANGLE: RECT = RECT {
    left: 14,
    top: 12,
    right: 420,
    bottom: 122,
};

#[test]
#[ignore = "needs an interactive Windows desktop with TSF"]
fn seeded_later_lines_cannot_hit_the_first_paragraph() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    let doc = Document::new(FIELD, 1, "🦊ab\r\n中文\n\nthird").unwrap();
    let store = Store::multiline(hwnd, doc);
    let binding = Binding::focus(&store)?;
    show(hwnd)?;
    let line = Line::new()?;
    line.paint(&store, RECTANGLE, 96)?;
    let screen = unsafe { binding.context().GetActiveView()?.GetScreenExt()? };
    let point = |row| {
        Motion::ScreenPoint(POINT {
            x: screen.left + 1,
            y: screen.top + 22 * row + 8,
        })
    };
    for (row, index) in [(0, 0), (1, 6), (2, 9), (3, 10)] {
        store.navigate(point(row), false)?;
        assert_eq!(store.selection(), index..index);
    }
    store.insert("!秀")?;
    assert_eq!(
        store.navigate(point(0), false).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    line.paint(&store, RECTANGLE, 96)?;
    store.navigate(point(3), false)?;
    assert_eq!(store.selection(), 10..10);
    Ok(())
}

#[test]
#[ignore = "needs an interactive Windows desktop with TSF"]
fn seeded_tsf_ranges_follow_scroll_and_reflow() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    let doc = Document::new(FIELD, 1, "W0\nW1\nW2\nW3\nW4\nW5\nW6\nW7\nW8\nW9").unwrap();
    let store = Store::multiline(hwnd, doc);
    let binding = Binding::focus(&store)?;
    show(hwnd)?;
    let line = Line::new()?;
    assert_eq!(line.draw(&store, RECTANGLE, 96, 0)?, 6);
    let owns_caret = || unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, None), &mut info).unwrap();
        info.hwndCaret == hwnd
    };
    assert!(owns_caret());
    let (first, clip, hit) = query(&binding, 0)?;
    assert_eq!((clip, hit), (false, Some(0)));
    let (fourth, clip, hit) = query(&binding, 9)?;
    assert_eq!((clip, hit), (false, Some(9)));
    assert_eq!(fourth.top - first.top, 66);
    assert_eq!(line.draw(&store, RECTANGLE, 96, 0)?, 0);
    assert_eq!(line.draw(&store, RECTANGLE, 96, 3)?, 3);
    assert!(!owns_caret(), "offscreen caret still visible");
    assert_eq!(query(&binding, 0)?, (RECT::default(), true, None));
    assert_eq!(query(&binding, 9)?, (first, false, Some(9)));
    assert_eq!(store.selection(), 0..0);
    store.navigate(Motion::Home, false)?;
    line.paint(&store, RECTANGLE, 96)?;
    assert!(owns_caret());
    assert_eq!(query(&binding, 0)?, (first, false, Some(0)));
    line.draw(&store, RECTANGLE, 96, 3)?;
    line.draw(&store, RECTANGLE, 96, -3)?;
    assert_eq!(query(&binding, 0)?, (first, false, Some(0)));
    store.insert("W0 long words W1 long words W2 long words ")?;
    let narrow = RECT {
        right: 140,
        ..RECTANGLE
    };
    line.paint(&store, narrow, 96)?;
    let wrapped = query(&binding, 14)?;
    assert_eq!((wrapped.1, wrapped.2), (false, Some(14)));
    assert!(wrapped.0.top > first.top);
    line.paint(&store, RECTANGLE, 96)?;
    let wide = query(&binding, 14)?;
    assert_eq!(wide.0.top, first.top);
    assert_eq!(wide.2, Some(14));
    Ok(())
}

#[test]
#[ignore = "needs an interactive Windows desktop"]
fn seeded_vertical_selection_keeps_its_column_across_short_lines() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    let mut doc = Document::new(FIELD, 1, "abcdef\nx\nabcdef\n").unwrap();
    doc.select(4..4).unwrap();
    let store = Store::multiline(hwnd, doc);
    show(hwnd)?;
    let line = Line::new()?;
    line.paint(&store, RECTANGLE, 96)?;
    for (motion, expected) in [
        (Motion::Down, 4..8),
        (Motion::Down, 4..13),
        (Motion::Down, 4..16),
        (Motion::Up, 4..13),
        (Motion::Up, 4..8),
        (Motion::Up, 4..4),
    ] {
        store.navigate(motion, true)?;
        assert_eq!(store.selection(), expected);
        assert_eq!(line.draw(&store, RECTANGLE, 96, 0)?, 0);
    }
    Ok(())
}

#[test]
#[ignore = "needs an interactive Windows desktop with TSF"]
fn seeded_page_motion_preserves_screen_row_and_column() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    let text = "abcdef\r\n".repeat(6) + "x\r\n" + &"abcdef\r\n".repeat(13);
    let mut doc = Document::new(FIELD, 1, &text).unwrap();
    doc.select(20..20).unwrap();
    let store = Store::multiline(hwnd, doc);
    let binding = Binding::focus(&store)?;
    show(hwnd)?;
    let line = Line::new()?;
    line.paint(&store, RECTANGLE, 96)?;
    let initial = query(&binding, 16)?.0;
    // Five rows fit. Keep one row of overlap and the original horizontal
    // position even when a paragraph is too short to reach it.
    for (motion, end, first) in [
        (Motion::PageDown, 49, 48),
        (Motion::PageDown, 79, 75),
        (Motion::PageUp, 49, 48),
        (Motion::PageUp, 20, 16),
    ] {
        let err = store.navigate(motion, true).unwrap_err();
        assert_eq!(err.code(), TS_E_NOLAYOUT);
        line.paint_for_navigation(&store, RECTANGLE, 96, motion)?;
        store.navigate(motion, true)?;
        assert_eq!(store.selection(), 20..end);
        line.paint(&store, RECTANGLE, 96)?;
        let (r, clipped, hit) = query(&binding, first)?;
        assert!(!clipped);
        assert_eq!(r.top, initial.top);
        assert_eq!(hit, Some(first));
    }
    Ok(())
}

#[test]
#[ignore = "needs an interactive Windows desktop"]
fn seeded_page_down_counts_wrapped_rows_at_each_scale() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let line = Line::new()?;
    for (dpi, rows) in [(96, 4), (144, 2)] {
        let mut doc = Document::new(FIELD, 1, &"hello world ".repeat(100)).unwrap();
        doc.select(2..2).unwrap();
        let store = Store::multiline(hwnd, doc);
        line.paint(&store, RECTANGLE, dpi)?;
        store.navigate(Motion::PageDown, true)?;
        let page = store.selection();
        assert!(page.end > 2);
        line.paint(&store, RECTANGLE, dpi)?;
        store.navigate(Motion::PageUp, true)?;
        assert_eq!(store.selection(), 2..2);
        for _ in 0..rows {
            line.paint(&store, RECTANGLE, dpi)?;
            store.navigate(Motion::Down, true)?;
        }
        assert_eq!(store.selection(), page);
    }
    Ok(())
}

use std::time::Instant;
use windows::Win32::Graphics::{DirectWrite::*, Gdi::*};

fn sample(hwnd: HWND, area: RECT) -> Result<Vec<u32>> {
    pixels_across(hwnd, area, 96)
}

#[path = "field/readback.rs"]
mod readback;
use readback::pixels_across;

#[test]
#[ignore = "run alone on a signed-in Windows desktop with color emoji"]
fn seeded_inverted_selection_loses_system_colors_and_emoji() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    let text = "█🦊    W line with enough words to wrap\nnext";
    let store = Store::multiline(hwnd, Document::new(FIELD, 1, text).unwrap());
    let binding = Binding::focus(&store)?;
    show(hwnd)?;
    let line = Line::new()?;
    let area = RECT {
        right: 156,
        ..RECTANGLE
    };
    line.paint(&store, area, 96)?;
    let caret = store.owned_caret()?.unwrap();
    let wrapped = query(&binding, 32)?;
    assert!(wrapped.0.top > query(&binding, 0)?.0.top);
    let before = sample(hwnd, area)?;
    let background = unsafe { GetSysColor(COLOR_HIGHLIGHT) };
    let foreground = unsafe { GetSysColor(COLOR_HIGHLIGHTTEXT) };
    for _ in 0..3 {
        store.navigate(Motion::Right, true)?;
    }
    assert_eq!(store.selected_text()?, "█🦊 ");
    assert_eq!(line.draw(&store, area, 96, 0)?, 0);
    assert!(store.owned_caret()?.is_none());
    let selected = sample(hwnd, area)?;
    let bounds = store.selection_bounds()?;
    let screen = unsafe { binding.context().GetActiveView()?.GetScreenExt()? };
    let mut paper = 0;
    let mut ink = 0;
    let mut orange = 0;
    for (i, (&a, &b)) in before.iter().zip(&selected).enumerate() {
        let x = screen.left + (i % 96) as i32;
        let y = screen.top + (i / 96) as i32;
        if !(bounds.left..bounds.right).contains(&x) || !(bounds.top..bounds.bottom).contains(&y) {
            assert_eq!(a, b, "changed unselected pixel at {i}");
            continue;
        }
        paper += usize::from(b == background);
        ink += usize::from(a == 0 && b == foreground);
        let [r, g, blue, _] = a.to_le_bytes();
        if r > 185 && (55..180).contains(&g) && blue < 100 && a == b {
            orange += 1;
        }
    }
    assert!(paper > 120, "missing Windows highlight");
    assert!(ink > 50, "missing selected text color");
    assert!(orange > 8, "selection recolored the fox");
    assert_eq!(query(&binding, 32)?, wrapped);
    store.navigate(Motion::Home, false)?;
    assert_eq!(line.draw(&store, area, 96, 0)?, 0);
    assert_eq!(store.owned_caret()?, Some(caret));
    let after = sample(hwnd, area)?;
    assert!(before
        .iter()
        .zip(after)
        .enumerate()
        .all(|(i, (&a, b))| { (i % 96) < (caret.right - area.left) as usize || a == b }));
    Ok(())
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_decorations_follow_selection_and_contrast() -> Result<()> {
    use exact_windows_editor::tsf::Contrast;
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let store = Store::multiline(hwnd, Document::new(FIELD, 1, "█████").unwrap());
    let binding = Binding::focus(&store)?;
    let line = Line::decorated(|_, _| {
        // The first two colors match the selection and contrast backgrounds.
        vec![
            Decoration {
                range: 0..5,
                italic: false,
                rgba: unsafe { GetSysColor(COLOR_HIGHLIGHT) }.swap_bytes() | 255,
                ..Decoration::default()
            },
            Decoration {
                range: 2..5,
                italic: true,
                rgba: 0x000000ff,
                ..Decoration::default()
            },
            Decoration {
                range: 3..4,
                italic: false,
                rgba: 0xff000000,
                ..Decoration::default()
            },
        ]
    })?;
    line.paint(&store, RECTANGLE, 96)?;
    let screen = unsafe { binding.context().GetActiveView()?.GetScreenExt()? };
    let indices = [0, 1, 2, 3, 4].map(|i| {
        let b = query(&binding, i).unwrap().0;
        let x = (b.left + b.right) / 2 - screen.left;
        let y = (b.top + b.bottom) / 2 - screen.top;
        (y * 96 + x) as usize
    });
    let read = || -> Result<_> {
        assert_eq!(line.draw(&store, RECTANGLE, 96, 0)?, 0);
        let pixels = sample(hwnd, RECTANGLE)?;
        Ok(indices.map(|i| pixels[i]))
    };
    let authored = unsafe { GetSysColor(COLOR_HIGHLIGHT) };
    let selected = unsafe { GetSysColor(COLOR_HIGHLIGHTTEXT) };
    let original = read()?;
    store.select_span(1..4)?;
    let highlight = read()?;
    let yellow = 0x00ffff;
    line.set_contrast(Some(Contrast {
        paper: COLORREF(0),
        text: COLORREF(yellow),
    }));
    let contrast = read()?;
    store.select_span(5..5)?;
    let collapsed = read()?;
    line.set_contrast(None);
    assert_eq!(read()?, original);
    assert_eq!(original, [authored, authored, 0, 0xffffff, 0]);
    assert_eq!(
        [highlight, contrast, collapsed],
        [
            [authored, selected, selected, authored, 0],
            [yellow, selected, selected, authored, yellow],
            [yellow, yellow, yellow, 0, yellow],
        ]
    );
    Ok(())
}

fn file(lines: usize) -> String {
    let mut text = String::with_capacity(lines * 64);
    for i in 0..lines {
        let label = format!("{i:05}: Report on visits to the museum");
        text.push_str(&format!("{label:<63}"));
        text.push(if i + 1 == lines { ' ' } else { '\n' });
    }
    assert_eq!(text.len(), lines * 64);
    text
}

#[test]
#[ignore = "measure in release mode on the dedicated Windows desktop"]
fn seeded_whole_file_reshape_or_lost_decorations() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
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
    show(hwnd)?;
    let line = Line::decorated(|_, _| {
        vec![
            Decoration {
                range: 0..6,
                italic: false,
                rgba: 0x1540f0ff,
                ..Decoration::default()
            },
            Decoration {
                range: 7..13,
                italic: true,
                rgba: 0x185359ff,
                ..Decoration::default()
            },
        ]
    })?;
    for count in [2048, 16384] {
        let mut doc = Document::new(FIELD, 1, &file(count)).unwrap();
        let point = count / 2 * 64 + 8;
        doc.select(point..point).unwrap();
        let store = Store::multiline(hwnd, doc);
        store.enable_history();
        let _binding = Binding::focus(&store)?;
        let area = RECT {
            left: 14,
            top: 12,
            right: 718,
            bottom: 452,
        };
        Line::new()?.paint(&store, area, 96)?;
        let plain = sample(hwnd, area)?;
        store.invalidate_layout();
        let first = line.draw(&store, area, 96, 0)?;
        assert_eq!(first, 22);
        assert_eq!(line.draw(&store, area, 96, 0)?, 0);
        let pixels = sample(hwnd, area)?;
        let blue = |rgb: u32| ((rgb >> 16) & 255) as i32 - (rgb & 255) as i32;
        let gain = pixels
            .iter()
            .zip(&plain)
            .filter(|(a, b)| blue(**a) - blue(**b) > 90)
            .count();
        assert!(gain > 80, "colored prefix missing, {gain} new blue pixels");
        let mut elapsed = Vec::new();
        for i in 0..220 {
            let start = Instant::now();
            store.navigate(Motion::Left, true)?;
            store.insert(if i % 2 == 0 { "X" } else { "R" })?;
            let rebuilt = line.draw(&store, area, 96, 0)?;
            unsafe {
                GdiFlush().ok()?;
            }
            let time = start.elapsed();
            assert_eq!(rebuilt, 1);
            let edits = store.take_edits();
            assert_eq!(edits.len(), 1);
            assert_eq!(edits[0].replaced, point - 1..point);
            if i >= 20 {
                elapsed.push(time);
            }
        }
        elapsed.sort_unstable();
        println!(
            "{count} lines, edit through flush, n=200 p50={:?} p95={:?} max={:?}",
            elapsed[99], elapsed[189], elapsed[199]
        );
        assert!(pixels == sample(hwnd, area)?);
        store.invalidate_layout();
        assert_eq!(line.draw(&store, area, 96, 0)?, first);
        assert!(pixels == sample(hwnd, area)?);
    }
    Ok(())
}

#[test]
#[ignore = "needs an interactive Windows desktop"]
fn seeded_end_keeps_the_caret_on_the_same_wrapped_row() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    let doc = Document::new(
        FIELD,
        1,
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    )
    .unwrap();
    let store = Store::multiline(hwnd, doc);
    show(hwnd)?;
    let line = Line::new()?;
    let narrow = RECT {
        right: 125,
        ..RECTANGLE
    };
    line.paint(&store, narrow, 96)?;
    let initial = sample(hwnd, narrow)?;
    store.navigate(Motion::LineEnd, false)?;
    let end = store.selection().start;
    assert!((3..30).contains(&end));
    line.paint(&store, narrow, 96)?;
    store.navigate(Motion::LineStart, false)?;
    assert_eq!(store.selection(), 0..0);
    line.paint(&store, narrow, 96)?;
    assert!(initial == sample(hwnd, narrow)?);
    store.navigate(Motion::Down, false)?;
    assert_eq!(store.selection(), end..end);
    line.paint(&store, narrow, 96)?;
    store.navigate(Motion::LineStart, false)?;
    assert_eq!(store.selection(), end..end);
    Ok(())
}

#[test]
#[ignore = "needs an interactive Windows desktop with TSF"]
fn seeded_line_split_cannot_reuse_shifted_offsets_or_old_dpi() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    let doc = Document::new(FIELD, 1, "W0W1\nW2\nW3").unwrap();
    let store = Store::multiline(hwnd, doc);
    let binding = Binding::focus(&store)?;
    show(hwnd)?;
    let line = Line::new()?;
    assert_eq!(line.draw(&store, RECTANGLE, 96, 0)?, 3);
    let second = query(&binding, 5)?.0;
    for _ in 0..2 {
        store.navigate(Motion::Right, false)?;
    }
    store.insert("\r\n")?;
    assert_eq!(line.draw(&store, RECTANGLE, 96, 0)?, 2);
    assert_eq!(query(&binding, 4)?, (second, false, Some(4)));
    let third = query(&binding, 7)?;
    assert_eq!((third.0.top - second.top, third.2), (22, Some(7)));
    store.delete(false)?;
    assert_eq!(store.selection(), 2..2);
    assert_eq!(line.draw(&store, RECTANGLE, 96, 0)?, 1);
    assert_eq!(query(&binding, 5)?, (second, false, Some(5)));
    assert_eq!(line.draw(&store, RECTANGLE, 192, 0)?, 3);
    let scaled = query(&binding, 5)?;
    assert_eq!(scaled.0.top - query(&binding, 0)?.0.top, 44);
    assert_eq!(scaled.2, Some(5));
    Ok(())
}

#[path = "multiline/bidi.rs"]
mod bidi;
#[path = "desktop/isolated.rs"]
mod isolated;

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_hard_break_arrows_match_a_measured_neighbor() -> Result<()> {
    use Motion::*;
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let reference = Line::new()?;
    let line = Line::interactive(hwnd)?;
    let long = "🦊Latin עברית كتب ".repeat(456);
    for (dpi, br) in [(96, "\n"), (120, "\r\n"), (144, "\n"), (192, "\r\n")] {
        let area = RECT {
            bottom: RECTANGLE.top + (22 * dpi + 48) / 96,
            ..RECTANGLE
        };
        for (motion, edge, immediate) in [
            (Left, "W", true),
            (Left, "ffi", true),
            (Right, "A", true),
            (Down, "A", true),
            (Left, "end.)", true),
            (Left, "東京。", true),
            (Left, "かな", true),
            (Right, "été", true),
            (Down, "К", true),
            (Right, "[a]", true),
            (Down, "「東", true),
            (Right, "(א", false),
            (Left, "א)", false),
            (Left, "א", false),
            (Right, "א", false),
            (Down, "א", false),
            (Left, "W ", false),
            (Left, "🦊", false),
            (Right, "A\u{301}", false),
            (Left, "\u{202e}W", false),
        ] {
            let (text, at, target) = if matches!(motion, Left) {
                let end = long.encode_utf16().count() + edge.encode_utf16().count();
                (format!("{long}{edge}{br}abc"), end + br.len(), end)
            } else {
                let point = if matches!(motion, Down) { 0 } else { 3 };
                (format!("abc{br}{edge}{long}"), point, 3 + br.len())
            };
            let make = || {
                let mut doc = Document::new(FIELD, 1, &text).unwrap();
                doc.select(at..at).unwrap();
                Store::multiline(hwnd, doc)
            };
            if matches!(motion, Left) && immediate {
                // In a clipped field the right edge may hit a different glyph.
                let clipped = make();
                clipped.set_wrap_width(512)?;
                line.paint(&clipped, area, dpi as u32)?;
                let old = clipped.edit_target();
                assert_eq!(
                    clipped.navigate(Left, false).unwrap_err().code(),
                    TS_E_NOLAYOUT
                );
                assert!(clipped.edit_target() == old);
            }
            for extend in [false, true] {
                let store = make();
                let fresh = make();
                line.paint(&store, area, dpi as u32)?;
                let old = store.edit_target();
                let result = store.navigate(motion, extend);
                if !immediate {
                    assert_eq!(result.unwrap_err().code(), TS_E_NOLAYOUT, "{edge:?}");
                    assert!(store.edit_target() == old);
                    continue;
                }
                result?;
                reference.paint(&fresh, area, dpi as u32)?;
                fresh.navigate(motion, extend)?;
                assert!(
                    store.edit_target() == fresh.edit_target(),
                    "{edge:?} at {dpi}"
                );
                let anchor = if extend { at } else { target };
                assert_eq!(store.selection(), anchor.min(target)..anchor.max(target));
                store.insert("🦊")?;
                fresh.insert("🦊")?;
                assert_eq!(store.value()?, fresh.value()?);
            }
        }
    }
    Ok(())
}

#[path = "multiline/reflow.rs"]
mod reflow;

#[test]
#[ignore = "requires a focused Windows desktop with color emoji"]
fn seeded_offscreen_runs_keep_color_and_selection_at_both_edges() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let full = Line::new()?;
    let visible = Line::interactive(hwnd)?;
    let phrase = "🦊a אב 12 z 👩🏾‍🔬東京e\u{305}\u{305}\u{305}☕✈️ ";
    let text = phrase.repeat(12);
    let step = phrase.encode_utf16().count();
    for dpi in [96, 120, 144, 192] {
        let area = RECT {
            right: RECTANGLE.left + 96,
            bottom: RECTANGLE.top + 2 * ((22 * dpi + 48) / 96) + 9,
            ..RECTANGLE
        };
        for wrap in [true, false] {
            for at in [0, 6 * step, 11 * step] {
                for end in [at, at + step] {
                    let capture = |line: &Line| -> Result<_> {
                        let mut doc = Document::new(FIELD, 1, &text).unwrap();
                        doc.select(at..end).unwrap();
                        let store = if wrap {
                            Store::multiline(hwnd, doc)
                        } else {
                            Store::new(hwnd, doc)
                        };
                        line.paint(&store, area, dpi as u32)?;
                        let caret = store.owned_caret()?;
                        store.clear_caret()?;
                        Ok((caret, sample(hwnd, area)?))
                    };
                    let (caret, pixels) = capture(&full)?;
                    let (actual, clipped) = capture(&visible)?;
                    assert_eq!(caret.is_some(), at == end);
                    assert_eq!(caret, actual);
                    assert!(
                        pixels == clipped,
                        "changed ink with wrap={wrap} at {at}..{end}, {dpi} DPI"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop with color emoji"]
fn seeded_retained_text_never_hides_an_edit() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let reference = Line::new()?;
    let interactive = Line::interactive(hwnd)?;
    let paragraph = "🦊a אב 12 z 👩🏾‍🔬東京e\u{305}\u{305}\u{305} ".repeat(10) + "W";
    // A single cluster can overflow the comparison budget even in this narrow field.
    let large = format!("{}🦊 A{}W", paragraph, "\u{301}".repeat(2100));
    let local = "東京の電車と駅 ភាសាខ្មែរ אב 12 🦊 ".repeat(32) + "W";
    let wide = "🇺🇦❤️🇬🇧❤️ ✈️❤️☝🏻☘️ 👩🏾‍🔬 אבג e\u{305}\u{305} ".repeat(20) + "אבגדW";
    for (dpi, paragraph, width) in [
        (96, &wide, 384),
        (120, &wide, 384),
        (144, &wide, 384),
        (192, &wide, 384),
        (96, &local, 96),
        (120, &local, 96),
        (144, &local, 96),
        (192, &local, 96),
        (96, &large, 96),
        (96, &paragraph, 96),
        (120, &paragraph, 96),
        (144, &paragraph, 96),
        (192, &paragraph, 96),
    ] {
        let make = || {
            let mut doc = Document::new(FIELD, 1, paragraph).unwrap();
            let end = paragraph.encode_utf16().count();
            doc.select(end..end).unwrap();
            doc.mark(Some(end - 1..end)).unwrap();
            let store = Store::multiline(hwnd, doc);
            store.enable_history();
            store
        };
        let expected = make();
        let actual = make();
        let area = RECT {
            right: RECTANGLE.left + width,
            ..RECTANGLE
        };
        let compare = |area, dpi| -> Result<_> {
            let capture = |line: &Line, store: &Store| -> Result<_> {
                line.paint(store, area, dpi)?;
                let caret = store.owned_caret()?;
                store.clear_caret()?;
                Ok((caret, pixels_across(hwnd, area, width)?))
            };
            let (caret, pixels) = capture(&reference, &expected)?;
            let (shown, ink) = capture(&interactive, &actual)?;
            assert_eq!(actual.selection(), expected.selection());
            assert_eq!(caret, shown);
            assert!(
                pixels == ink,
                "stale pixels across {width}px at {dpi} DPI, selection {:?}",
                actual.selection()
            );
            Ok(pixels)
        };
        let marked = compare(area, dpi)?;
        for store in [&expected, &actual] {
            let sink = store.to_interface::<ITfContextOwnerCompositionSink>();
            unsafe {
                sink.OnEndComposition(None)?;
            }
            assert!(!store.is_composing());
        }
        let initial = compare(area, dpi)?;
        assert!(initial != marked);
        for store in [&expected, &actual] {
            store.insert("X")?;
        }
        let typed = compare(area, dpi)?;
        assert!(initial != typed);
        if paragraph == &large {
            continue;
        }
        for store in [&expected, &actual] {
            store.delete(false)?;
        }
        assert!(compare(area, dpi)? == initial);
        for store in [&expected, &actual] {
            assert!(store.undo()?);
        }
        assert!(compare(area, dpi)? == typed);
        for store in [&expected, &actual] {
            store.navigate(Motion::Left, true)?;
        }
        assert!(compare(area, dpi)? != typed);
        for store in [&expected, &actual] {
            store.insert("👩🏾‍🔬東京🦊ABCD")?;
        }
        let replaced = compare(area, dpi)?;
        if width == 384 {
            // Force the last word onto another line, then undo the scroll.
            let tail = "W".repeat(26);
            for store in [&expected, &actual] {
                store.stop_group();
                store.insert(&tail)?;
            }
            assert!(compare(area, dpi)? != replaced);
            for store in [&expected, &actual] {
                assert!(store.undo()?);
            }
            assert!(compare(area, dpi)? == replaced);
        }
        for store in [&expected, &actual] {
            store.insert("Y")?;
        }
        compare(
            RECT {
                bottom: area.bottom - 13,
                ..area
            },
            dpi,
        )?;
        compare(area, dpi)?;
        for store in [&expected, &actual] {
            store.invalidate_layout();
            store.insert("Z")?;
        }
        compare(area, dpi)?;
        for store in [&expected, &actual] {
            store.insert("Q")?;
        }
        compare(area, if dpi == 96 { 144 } else { 96 })?;
    }
    Ok(())
}

fn shifted_wraps(hwnd: HWND) -> Result<()> {
    use exact_windows_editor::tsf::SpanUnit::Line as Row;
    let doc = Document::new(FIELD, 1, "a\nWWWWWWWWWWWWWWWW\r\nz").unwrap();
    let store = Store::multiline(hwnd, doc);
    let binding = Binding::focus(&store)?;
    let line = Line::new()?;
    let area = RECT {
        right: 166,
        ..RECTANGLE
    };
    let check = |first: usize, next: usize| -> Result<usize> {
        let cut = store.span_step(first, Row, true)?;
        assert!((first + 1..first + 16).contains(&cut));
        let above = query(&binding, cut as i32 - 1)?.0;
        let below = query(&binding, cut as i32)?.0;
        assert_eq!(below.top - above.top, 22);
        assert_eq!(store.span_step(cut, Row, false)?, first);
        assert_eq!(store.span_step(cut + 1, Row, false)?, cut);
        assert_eq!(store.span_step(cut, Row, true)?, next);
        assert_eq!(store.span_step(next, Row, false)?, cut);
        for (i, at) in [0, first, cut, next, next + 1].into_iter().enumerate() {
            for (j, dest) in [0, first, cut, next, next + 1].into_iter().enumerate() {
                let count = j as i32 - i as i32;
                assert_eq!(store.span_lines(at, count, false)?, (dest, count));
            }
        }
        assert_eq!(store.span_lines(cut + 1, -2, false)?, (first, -2));
        assert_eq!(store.span_lines(cut - 1, 2, false)?, (next, 2));
        assert_eq!(store.span_lines(cut, i32::MAX, true)?, (next, 1));
        assert_eq!(store.span_lines(next, i32::MAX, true)?, (next, 0));
        assert_eq!(store.span_lines(next + 1, i32::MIN, false)?, (0, -4));
        Ok(cut)
    };
    line.paint(&store, area, 96)?;
    let cut = check(2, 20)?;
    store.insert("🦊")?;
    assert_eq!(store.span_step(4, Row, true)?, 22);
    assert_eq!(store.span_lines(0, i32::MAX, false)?, (23, 3));
    assert!(store.span_lines(1, 1, false).is_err());
    assert_eq!(line.draw(&store, area, 96, 0)?, 1);
    assert_eq!(check(4, 22)?, cut + 2);
    store.select_span(20..21)?;
    store.insert("")?;
    assert_eq!(line.draw(&store, area, 96, 0)?, 0);
    assert_eq!(check(4, 21)?, cut + 2);
    line.paint(&store, RECTANGLE, 96)?;
    assert_eq!(store.span_step(4, Row, true)?, 21);
    assert_eq!(store.span_step(21, Row, false)?, 4);
    // A trailing separator can leave a zero-length DirectWrite row.
    store.select_span(0..22)?;
    store.insert("a\u{2028}b\u{2028}")?;
    line.paint(&store, RECTANGLE, 96)?;
    assert_eq!(store.span_lines(0, i32::MAX, false)?, (4, 2));
    assert_eq!(store.span_lines(4, i32::MIN, false)?, (0, -2));
    assert_eq!(store.span_lines(0, i32::MAX, true)?, (2, 1));
    Ok(())
}

#[test]
#[ignore = "compare range movement on an isolated Windows desktop"]
fn seeded_line_ranges_follow_the_painted_wraps() -> Result<()> {
    use exact_windows_editor::tsf::SpanUnit;

    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    shifted_wraps(hwnd)?;
    let source = "Latin עברית كتب ".repeat(4096);
    let end = source.encode_utf16().count();
    let store = Store::multiline(hwnd, Document::new(FIELD, 1, &source).unwrap());
    let _binding = Binding::focus(&store)?;
    let line = Line::new()?;
    let narrow = RECT {
        right: RECTANGLE.left + 144,
        ..RECTANGLE
    };
    line.paint(&store, narrow, 96)?;
    let walk = |kind| -> Result<_> {
        let mut at = 0;
        let mut count = 0;
        while at < end {
            let next = store.span_step(at, kind, true)?;
            assert!(next > at && next <= end);
            at = next;
            count += 1;
        }
        for _ in 0..count {
            at = store.span_step(at, kind, false)?;
        }
        assert_eq!(at, 0);
        Ok(count)
    };
    let rows = walk(SpanUnit::Line)?;
    assert!(rows > 512);
    let mut times = Vec::new();
    let mut batches = Vec::new();
    let mut controls = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        assert_eq!(walk(SpanUnit::Line)?, rows);
        times.push(start.elapsed());
        let start = Instant::now();
        let (last, forward) = store.span_lines(0, i32::MAX, false)?;
        let (first, back) = store.span_lines(last, i32::MIN, false)?;
        batches.push(start.elapsed());
        assert_eq!((last, forward, first, back), (end, rows, 0, -rows));
        let start = Instant::now();
        for _ in 0..rows {
            walk(SpanUnit::Paragraph)?;
        }
        controls.push(start.elapsed());
    }
    times.sort_unstable();
    batches.sort_unstable();
    controls.sort_unstable();
    println!("{rows} rows both ways, line {times:?}, bulk {batches:?}, paragraph {controls:?}");
    assert!(times[2] < controls[2] * 8);
    assert!(batches[2] * 4 < times[2]);
    Ok(())
}

#[test]
#[ignore = "compare long jumps across painted rows on a Windows desktop"]
fn seeded_paragraph_ranges_cross_the_view() -> Result<()> {
    use exact_windows_editor::tsf::SpanUnit;

    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let prefix = "🦊\r\n\n".repeat(4096);
    let first = prefix.encode_utf16().count();
    let source = prefix + "WWWWWWWWWWWWWWWW\r\n" + &"b\n\n".repeat(4096);
    let end = source.encode_utf16().count();
    let mut doc = Document::new(FIELD, 1, &source).unwrap();
    doc.select(first..first).unwrap();
    let store = Store::multiline(hwnd, doc);
    let _binding = Binding::focus(&store)?;
    let jump = |rows: i32| -> Result<()> {
        assert_eq!(store.span_lines(0, i32::MAX, false)?, (end, rows));
        assert_eq!(store.span_lines(end, i32::MIN, false)?, (0, -rows));
        Ok(())
    };
    jump(16385)?;
    let line = Line::new()?;
    line.paint(
        &store,
        RECT {
            right: 166,
            ..RECTANGLE
        },
        96,
    )?;
    let cut = store.span_step(first, SpanUnit::Line, true)?;
    assert!((first + 1..first + 16).contains(&cut));
    assert_eq!(store.span_lines(0, 8193, false)?, (cut, 8193));
    assert_eq!(store.span_lines(end, -8193, false)?, (cut, -8193));
    assert_eq!(store.span_lines(3, i32::MAX, true)?, (end - 1, 16385));
    assert_eq!(store.span_lines(end - 1, 1, true)?, (end - 1, 0));
    jump(16386)?;

    let mut single = Vec::new();
    let mut bulk = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        jump(16386)?;
        bulk.push(start.elapsed());
        let start = Instant::now();
        let mut at = 0;
        for _ in 0..16386 {
            at = store.span_step(at, SpanUnit::Line, true)?;
        }
        assert_eq!(at, end);
        single.push(start.elapsed());
    }
    single.sort_unstable();
    bulk.sort_unstable();
    println!("16385 paragraphs with one wrap, single forward {single:?}, bulk both ways {bulk:?}");
    assert!(bulk[2] * 4 < single[2]);
    Ok(())
}
