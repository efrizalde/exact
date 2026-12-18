#[path = "reflow/composition.rs"]
mod composition;
#[path = "reflow/dense.rs"]
mod dense;
#[path = "reflow/jumps.rs"]
mod jumps;

use super::*;
use std::time::Duration;
use windows::Win32::UI::WindowsAndMessaging::*;

fn await_paint(hwnd: HWND, deadline: Instant) -> Result<()> {
    unsafe {
        while !GetUpdateRect(hwnd, None, false).as_bool() {
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_millis();
            assert!(remaining > 0, "missing repaint after shaping");
            MsgWaitForMultipleObjectsEx(None, remaining as u32, QS_PAINT, MWMO_INPUTAVAILABLE);
        }
        ValidateRect(Some(hwnd), None).ok()?;
    }
    Ok(())
}

fn draw(hwnd: HWND, line: &Line, store: &Store) -> Result<usize> {
    draw_at(hwnd, line, store, RECTANGLE, 96)
}

fn draw_at(hwnd: HWND, line: &Line, store: &Store, area: RECT, dpi: u32) -> Result<usize> {
    let shaped = match line.draw(store, area, dpi, 0) {
        Err(e) if e.code() == TS_E_NOLAYOUT => finish(hwnd, line, store, area, dpi)?,
        result => result?,
    };
    unsafe {
        GdiFlush().ok()?;
    }
    Ok(shaped)
}

fn finish(hwnd: HWND, line: &Line, store: &Store, area: RECT, dpi: u32) -> Result<usize> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "layout did not converge");
        await_paint(hwnd, deadline)?;
        match line.draw(store, area, dpi, 0) {
            Err(e) if e.code() == TS_E_NOLAYOUT => (),
            result => return result,
        }
    }
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_home_uses_the_logical_width_before_pixel_rounding() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let line = Line::interactive(hwnd)?;
    for (phrase, count, dips) in [
        ("a א12ב כ 34 x ", 8, 149),
        ("Latin עברית كتب ", 8, 153),
        ("Latin עברית كتب ", 512, 153),
    ] {
        let text = format!("東京{}W", phrase.repeat(count));
        let end = text.encode_utf16().count();
        let mut doc = Document::new(FIELD, 1, &text).unwrap();
        doc.select(end..end).unwrap();
        let store = Store::multiline(hwnd, doc);
        let _binding = Binding::focus(&store)?;
        let home = |width, dpi| -> Result<_> {
            let area = RECT {
                right: RECTANGLE.left + (dips * dpi + 48) / 96,
                ..RECTANGLE
            };
            store.set_wrap_width(width)?;
            store.navigate(Motion::End, false)?;
            if let Err(error) = line.paint(&store, area, dpi as u32) {
                assert_eq!(error.code(), TS_E_NOLAYOUT);
                finish(hwnd, &line, &store, area, dpi as u32)?;
            }
            store.navigate(Motion::LineStart, false)?;
            Ok((store.selection(), store.edit_target()))
        };
        let reference = home(dips, 96)?;
        // A one-DIP change can leave the rounded clip unchanged.
        let other = home(dips - 1, 120)?;
        assert!(other.1 != reference.1);
        for dpi in [120, 144, 192] {
            let got = home(dips, dpi)?;
            assert_eq!(got.0, reference.0, "{dips} DIPs at {dpi} DPI, {end} units");
            assert!(got.1 == reference.1, "changed side of a bidi boundary");
        }
        store.insert("X")?;
        assert_eq!(store.take_edits()[0].replaced, reference.0);
    }
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_single_line_caret_moves_before_the_text_scrolls() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let line = Line::new()?;
    let short = "wide ".repeat(24) + "end  ";
    let long = "A paragraph with words and spaces. ".repeat(1872) + "end  ";
    let reversed = format!("{short}אבגדה");
    // The first Hebrew letter sits at the right edge of the field.
    for (dpi, text, edge) in [
        (96, &short, short.len()),
        (144, &short, short.len()),
        (144, &reversed, short.len()),
        (96, &long, long.len()),
        (120, &long, long.len()),
        (144, &long, long.len()),
        (192, &long, long.len()),
    ] {
        let mut doc = Document::new(FIELD, 1, text).unwrap();
        doc.select(edge..edge).unwrap();
        let store = Store::new(hwnd, doc);
        let binding = Binding::focus(&store)?;
        let paint = || -> Result<_> {
            line.paint(&store, RECTANGLE, dpi)?;
            Ok(store.owned_caret()?.unwrap())
        };
        let right = paint()?;
        assert_eq!(right.right, RECTANGLE.right - 1);
        let last = edge as i32 - 3;
        let glyph = query(&binding, last)?;
        assert_eq!(glyph.2, Some(last));
        assert!(query(&binding, 0)?.1);
        for _ in 0..4 {
            store.navigate(Motion::Left, false)?;
            assert!(
                paint()?.left < right.left,
                "caret stuck at {dpi} DPI, position {edge}"
            );
            assert_eq!(query(&binding, last)?, glyph, "visible text scrolled");
        }
        let cursor = store.owned_caret()?;
        let narrower = RECT {
            right: RECTANGLE.right - 4,
            ..RECTANGLE
        };
        store.invalidate_geometry();
        line.paint(&store, narrower, dpi)?;
        assert_eq!(
            store.owned_caret()?,
            cursor,
            "resize moved the visible caret"
        );
        assert_eq!(query(&binding, last)?, glyph);
        let wider = RECT {
            right: RECTANGLE.right + 40,
            ..RECTANGLE
        };
        store.invalidate_geometry();
        line.paint(&store, wider, dpi)?;
        let mut moved = glyph.0;
        unsafe { OffsetRect(&mut moved, 40, 0).ok()? };
        assert_eq!(query(&binding, last)?, (moved, false, Some(last)));
        store.navigate(Motion::Home, false)?;
        let left = paint()?;
        assert_eq!(left.left, RECTANGLE.left);
        assert_eq!(query(&binding, 0)?.2, Some(0));
        assert!(query(&binding, last)?.1);
        if edge == text.encode_utf16().count() {
            store.navigate(Motion::End, false)?;
            assert_eq!(paint()?, right);
        }
        store.navigate(Motion::SelectAll, false)?;
        store.insert("end")?;
        assert!(paint()?.left < left.left + 60);
        assert_eq!(query(&binding, 0)?.2, Some(0));
    }
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_single_line_arrows_before_layout_match_directwrite() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let reference = Line::new()?;
    let prefix = "Latin עברית كتب ".repeat(512);
    let base = prefix.encode_utf16().count();
    let limit = format!("x{}", ".".repeat(64));
    for (word, column) in [
        ("head", 0),
        ("tail", 4),
        ("tail!", 5),
        ("tail)", 5),
        ("a(b", 2),
        ("a[42]b", 3),
        ("א(Foo)", 6),
        ("東京。", 3),
        ("tail...", 6),
        (&limit, 65),
        ("v2.0", 2),
        ("a+b", 1),
        ("run #42", 7),
        ("$12.50 only", 0),
        ("end ", 4),
        ("a  b", 2),
        ("東京/大阪", 3),
        ("office", 2),
        ("office", 3),
        ("été", 1),
        ("東京です", 2),
        ("אבגד", 2),
        ("كتب", 1),
        ("لا", 1),
        ("हवन", 1),
        ("ไทย", 2),
        ("abcאבג", 2),
        ("אבcd", 1),
        ("𐐀𐐁", 2),
    ] {
        let (text, point) = if column == 0 {
            (format!("{word}{prefix}"), 0)
        } else {
            (format!("{prefix}{word}"), base + column)
        };
        let end = text.encode_utf16().count();
        for (motion, extend) in [(Motion::Left, false), (Motion::Right, true)] {
            if (point == 0 && !extend) || (point == end && extend) {
                continue;
            }
            let document = || {
                let mut doc = Document::new(FIELD, 1, &text).unwrap();
                doc.select(point..point).unwrap();
                Store::new(hwnd, doc)
            };
            let expected = document();
            reference.paint(&expected, RECTANGLE, 96)?;
            expected.navigate(motion, extend)?;
            let actual = document();
            let line = Line::interactive(hwnd)?;
            assert_eq!(
                line.paint(&actual, RECTANGLE, 96).unwrap_err().code(),
                TS_E_NOLAYOUT
            );
            actual.navigate(motion, extend)?;
            assert_eq!(
                actual.selection(),
                expected.selection(),
                "{word} at {column}"
            );
            assert!(
                actual.edit_target() == expected.edit_target(),
                "{word} at {column}"
            );
            assert!(actual.preparing());
            assert_eq!(actual.selection_bounds().unwrap_err().code(), TS_E_NOLAYOUT);
        }
    }
    Ok(())
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_uncertain_arrows_still_require_layout() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let prefix = "W".repeat(8192);
    let beyond = ".".repeat(65);
    let marks = "e".to_owned() + &"\u{301}".repeat(64);
    let both: &[Motion] = &[Motion::Left, Motion::Right];
    for (tail, range, wrapped, directions) in [
        (beyond.as_str(), 65..65, false, both),
        ("abאב", 2..2, false, &[Motion::Right]),
        ("א(א)", 4..4, false, both),
        ("a(א", 2..2, false, &[Motion::Right]),
        ("אב!", 3..3, false, both),
        ("ابت12", 5..5, false, both),
        ("a!אב", 1..1, false, both),
        ("a!\u{301}", 1..1, false, both),
        ("a\u{2067}end!", 6..6, false, both),
        ("\u{202b}end!", 5..5, false, both),
        ("ab🦊", 4..4, false, both),
        ("e\u{301}x", 2..2, false, &[Motion::Left]),
        ("be\u{301}", 1..1, false, &[Motion::Left]),
        ("be\u{200d}", 1..1, false, both),
        ("xא\u{301}y", 1..1, true, both),
        ("xש\u{5b8}\u{5b8}y", 1..1, false, both),
        ("xك\u{10ef0}y", 1..1, true, both),
        ("be\u{301}\u{200c}", 1..1, true, both),
        ("\u{202e}e\u{301}", 1..1, true, both),
        (marks.as_str(), 0..0, true, both),
        ("\u{600}ab", 2..2, false, &[Motion::Left]),
        ("\u{202e}abc", 3..3, false, both),
        ("\u{202d}אב", 2..2, false, both),
        ("אב", 2..2, false, both),
        ("abאב", 2..3, false, both),
        ("tail", 2..2, true, &[Motion::Left]),
        ("abאב", 3..4, true, both),
        (marks.as_str(), 65..65, true, both),
        ("end \u{301}", 5..5, true, both),
        ("אב)", 3..3, true, both),
        ("אב!", 3..3, true, both),
        ("ابت12", 5..5, true, both),
        ("e.\u{301}", 3..3, true, both),
        ("א\u{301}", 2..2, true, both),
        ("1️⃣", 3..3, true, both),
        ("\u{202e}🦊", 3..3, true, both),
        ("\u{202e}end", 4..4, true, both),
        ("אב", 2..2, true, both),
    ] {
        let mut doc = Document::new(FIELD, 1, &format!("{prefix}{tail}")).unwrap();
        doc.select(prefix.len() + range.start..prefix.len() + range.end)
            .unwrap();
        let store = if wrapped {
            Store::multiline(hwnd, doc)
        } else {
            Store::new(hwnd, doc)
        };
        let line = Line::interactive(hwnd)?;
        assert_eq!(
            line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        let target = store.edit_target();
        for &motion in directions {
            let result = store.navigate(motion, false);
            assert_eq!(
                result.err().map(|e| e.code()),
                Some(TS_E_NOLAYOUT),
                "{tail} at {range:?}"
            );
            assert!(store.edit_target() == target);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_edit_before_the_visible_tail_retires_its_direction() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = "Latin עברית كتب ".repeat(4096) + "tail!";
    let end = text.encode_utf16().count();
    let store = Store::new(hwnd, Document::new(FIELD, 1, &text).unwrap());
    let line = Line::interactive(hwnd)?;
    store.enable_history();
    let left = || -> Result<()> {
        store.navigate(Motion::End, false)?;
        assert_eq!(
            line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        store.navigate(Motion::Left, false)
    };
    left()?;
    let expected = end - 1..end - 1;
    assert_eq!(store.selection(), expected);
    for _ in 0..16 {
        store.navigate(Motion::Right, false)?;
        assert_eq!(store.selection(), end..end);
        store.navigate(Motion::Left, false)?;
        assert_eq!(store.selection(), expected);
    }
    store.navigate(Motion::Home, false)?;
    store.insert("\u{202e}")?;
    assert_eq!(left().unwrap_err().code(), TS_E_NOLAYOUT);
    assert_eq!(store.selection(), end + 1..end + 1);
    assert!(store.undo()?);
    left()?;
    assert_eq!(store.selection(), expected);
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_single_line_reflow_keeps_one_unwrapped_row() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = "Latin עברית كتب ".repeat(1024) + "tail";
    let end = text.encode_utf16().count();
    let mut doc = Document::new(FIELD, 1, &text).unwrap();
    doc.select(end..end).unwrap();
    let store = Store::new(hwnd, doc);
    let binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    // Leave a wrapped reply with identical text, revision and viewport.
    // A replacement control must still request its own unwrapped layout.
    let wrapped = Store::multiline(hwnd, Document::new(FIELD, 1, &text).unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    for _ in 0..2 {
        assert_eq!(
            line.paint(&wrapped, RECTANGLE, 96).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        await_paint(hwnd, deadline)?;
    }
    drop(wrapped);
    let defer = || -> Result<()> {
        assert_eq!(
            line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        assert!(store.preparing());
        assert!(store.owned_caret()?.is_none());
        assert_eq!(store.selection_bounds().unwrap_err().code(), TS_E_NOLAYOUT);
        Ok(())
    };
    defer()?;
    store.insert("W")?;
    defer()?;
    assert_eq!(finish(hwnd, &line, &store, RECTANGLE, 96)?, 1);
    let last = query(&binding, end as i32)?;
    assert_eq!(last.2, Some(end as i32));
    let before = sample(hwnd, RECTANGLE)?;
    store.navigate(Motion::Home, false)?;
    assert_eq!(line.draw(&store, RECTANGLE, 96, 0)?, 0);
    let first = query(&binding, 0)?;
    assert_eq!(first.2, Some(0));
    assert_eq!(first.0.top, last.0.top);
    assert!(query(&binding, end as i32)?.1);
    store.navigate(Motion::End, false)?;
    store.invalidate_layout();
    Line::new()?.paint(&store, RECTANGLE, 96)?;
    assert_eq!(query(&binding, end as i32)?, last);
    assert!(sample(hwnd, RECTANGLE)? == before);
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_burst_uses_the_latest_edit_and_resize() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text: String = "visit אבג books كتب again. "
        .chars()
        .cycle()
        .take(65536)
        .collect();
    let mut doc = Document::new(FIELD, 1, &text).unwrap();
    doc.select(32768..32769).unwrap();
    let store = Store::multiline(hwnd, doc);
    let binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    unsafe {
        ValidateRect(Some(hwnd), None).ok()?;
    }
    let start = Instant::now();
    assert_eq!(
        line.draw(&store, RECTANGLE, 96, 0).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    let cold = start.elapsed();
    unsafe {
        assert!(
            GetUpdateRect(hwnd, None, false).as_bool(),
            "missing opportunity to coalesce input before shaping"
        );
        ValidateRect(Some(hwnd), None).ok()?;
    }
    let area = RECT {
        right: 274,
        ..RECTANGLE
    };
    store.invalidate_layout();
    let edit = Instant::now();
    store.insert("W")?;
    assert_eq!(
        line.draw(&store, area, 120, 0).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    let dispatch = edit.elapsed();
    assert_eq!(
        store.navigate(Motion::Up, false).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    assert_eq!(finish(hwnd, &line, &store, area, 120)?, 1);
    unsafe {
        GdiFlush().ok()?;
    }
    println!(
        "65536 units cold dispatch {cold:?}, superseding edit {dispatch:?}, through paint {:?}",
        edit.elapsed()
    );
    assert_eq!(store.selection(), 32769..32769);
    let placed = query(&binding, 32768)?;
    assert_eq!(placed.2, Some(32768));
    store.navigate(Motion::Left, true)?;
    assert_eq!(line.draw(&store, area, 120, 0)?, 0);
    let pixels = sample(hwnd, area)?;
    store.invalidate_layout();
    Line::new()?.paint(&store, area, 120)?;
    assert_eq!(query(&binding, 32768)?, placed);
    assert!(sample(hwnd, area)? == pixels);
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_ready_rows_can_move_while_a_neighbor_is_shaping() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let reference = Line::new()?;
    let long = "עברית Latin كتب ".repeat(512);
    let row = "Row one אבג second line with 🦊 and a final word";
    let units = row.encode_utf16().count();
    for before in [true, false] {
        let (text, first) = if before {
            (format!("{long}\r\n{row}"), long.encode_utf16().count() + 2)
        } else {
            (format!("{row}\r\n{long}"), 0)
        };
        let make = |at| {
            let mut doc = Document::new(FIELD, 1, &text).unwrap();
            doc.select(at..at).unwrap();
            Store::multiline(hwnd, doc)
        };
        let edge = if before { first } else { first + units };
        let actual = make(edge);
        let expected = make(edge);
        let blocked = |motion| {
            let target = actual.edit_target();
            assert_eq!(
                actual.navigate(motion, false).unwrap_err().code(),
                TS_E_NOLAYOUT
            );
            assert!(actual.edit_target() == target);
        };
        let line = Line::interactive(hwnd)?;
        let narrow = RECT {
            right: 160,
            ..RECTANGLE
        };
        for (area, dpi) in [(narrow, 96), (RECTANGLE, 144)] {
            actual.invalidate_geometry();
            blocked(Motion::LineStart);
            reference.paint(&expected, area, dpi)?;
            assert_eq!(
                line.paint(&actual, area, dpi).unwrap_err().code(),
                TS_E_NOLAYOUT
            );
            for motion in [
                Motion::PageDown,
                Motion::PageUp,
                Motion::ScreenPoint(POINT::default()),
            ] {
                blocked(motion);
            }
            if dpi == 96 {
                for motion in if before {
                    [Motion::Left, Motion::Up]
                } else {
                    [Motion::Right, Motion::Down]
                } {
                    blocked(motion);
                }
            }
            for (motion, extend) in [
                (Motion::LineStart, false),
                (Motion::Right, true),
                (Motion::Left, false),
                (Motion::LineEnd, true),
                (if before { Motion::Down } else { Motion::Up }, false),
                (Motion::LineStart, false),
                (Motion::Right, false),
            ] {
                expected.navigate(motion, extend)?;
                actual.navigate(motion, extend)?;
                assert!(actual.edit_target() == expected.edit_target());
                assert!(actual.preparing());
                assert!(actual.owned_caret()?.is_none());
                assert_eq!(actual.selection_bounds().unwrap_err().code(), TS_E_NOLAYOUT);
            }
        }
        actual.insert("X")?;
        expected.insert("X")?;
        blocked(Motion::LineStart);
        assert!(actual.edit_target() == expected.edit_target());
        assert_eq!(
            line.paint(&actual, RECTANGLE, 144).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        finish(hwnd, &line, &actual, RECTANGLE, 144)?;
        let pixels = sample(hwnd, RECTANGLE)?;
        let caret = actual.owned_caret()?;
        assert!(caret.is_some());
        reference.paint(&expected, RECTANGLE, 144)?;
        assert_eq!(expected.owned_caret()?, caret);
        assert!(sample(hwnd, RECTANGLE)? == pixels);
    }
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_unfinished_vertical_move_uses_the_new_scale() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = format!("abcdef\n{}", "W".repeat(8192));
    let make = || {
        let mut doc = Document::new(FIELD, 1, &text).unwrap();
        doc.select(6..6).unwrap();
        Store::multiline(hwnd, doc)
    };
    let actual = make();
    let line = Line::interactive(hwnd)?;
    assert_eq!(
        line.paint(&actual, RECTANGLE, 96).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    assert_eq!(
        actual.navigate(Motion::Down, false).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    actual.invalidate_geometry();
    let fresh = Line::new()?;
    let expected = make();
    for store in [&actual, &expected] {
        fresh.paint(store, RECTANGLE, 192)?;
        store.navigate(Motion::Down, false)?;
    }
    assert_eq!(actual.selection(), expected.selection());
    Ok(())
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_neighbor_and_superseded_layouts_cannot_replace_the_live_view() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = format!("{}\r\n{}", "a".repeat(8192), "b".repeat(8192));
    let mut doc = Document::new(FIELD, 1, &text).unwrap();
    doc.select(8194..8194).unwrap();
    let store = Store::multiline(hwnd, doc);
    let binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    assert_eq!(
        line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    assert_eq!(finish(hwnd, &line, &store, RECTANGLE, 96)?, 2);
    let first = query(&binding, 8191)?;
    let second = query(&binding, 8194)?;
    assert_eq!(first.2, Some(8191));
    assert_eq!(second.2, Some(8194));
    assert_eq!(second.0.top - first.0.top, 22);
    store.insert("W")?;
    assert_eq!(
        line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    // Right crosses the next b. Down needs the missing rows.
    store.navigate(Motion::Right, false)?;
    assert_eq!(store.selection(), 8196..8196);
    assert_eq!(
        store.navigate(Motion::Down, false).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    // Submit the superseded paragraph. Let its actual worker completion
    // reach the window after a replacement that needs no worker.
    unsafe {
        ValidateRect(Some(hwnd), None).ok()?;
    }
    assert_eq!(
        line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    store.navigate(Motion::SelectAll, false)?;
    store.insert("abc")?;
    assert_eq!(line.draw(&store, RECTANGLE, 96, 0)?, 1);
    let before = query(&binding, 1)?;
    assert_eq!(before.2, Some(1));
    assert_eq!(finish(hwnd, &line, &store, RECTANGLE, 96)?, 0);
    assert_eq!(query(&binding, 1)?, before);
    assert_eq!(store.selection(), 3..3);
    Ok(())
}

fn shown(hwnd: HWND, text: &str) -> Result<(windows_core::ComObject<Store>, Binding, Line)> {
    let mut doc = Document::new(FIELD, 1, text).unwrap();
    doc.select(2..2).unwrap();
    let store = Store::multiline(hwnd, doc);
    store.enable_history();
    let binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    assert_eq!(
        line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    finish(hwnd, &line, &store, RECTANGLE, 96)?;
    Ok((store, binding, line))
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_history_recovers_the_entire_typing_group_without_reshaping() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let (store, binding, line) = shown(hwnd, &"Latin עברית كتب ".repeat(4096))?;
    let snapshot = || -> Result<_> { Ok((query(&binding, 2)?, sample(hwnd, RECTANGLE)?)) };
    let initial = snapshot()?;
    for unit in "WX".encode_utf16() {
        binding.character(unit)?;
        assert_eq!(
            line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        finish(hwnd, &line, &store, RECTANGLE, 96)?;
    }
    let typed = snapshot()?;
    assert!(typed != initial);
    for redo in [false, true, false, true] {
        let start = Instant::now();
        assert!(if redo { store.redo()? } else { store.undo()? });
        let shaped = draw(hwnd, &line, &store)?;
        println!(
            "65536 units redo={redo}, through flush {:?}",
            start.elapsed()
        );
        assert_eq!(shaped, 0, "repeated layout on history replay");
        assert_eq!(store.selection(), if redo { 4..4 } else { 2..2 });
        assert!(&snapshot()? == if redo { &typed } else { &initial });
    }
    store.invalidate_layout();
    assert!(store.undo()?);
    assert_eq!(
        line.draw(&store, RECTANGLE, 96, 0).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    assert_eq!(finish(hwnd, &line, &store, RECTANGLE, 96)?, 1);
    Ok(())
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_window_translation_keeps_lines_and_replaces_screen_coordinates() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let (store, binding, line) = shown(hwnd, &"Latin עברית كتب ".repeat(4096))?;
    line.draw(&store, RECTANGLE, 96, 5)?;
    let reading = store.visible_spans()?[0].start;
    assert!(reading > 2);
    let glyph = 304;
    let (old, clipped, hit) = query(&binding, glyph)?;
    assert!(!clipped && hit == Some(glyph));
    let before = sample(hwnd, RECTANGLE)?;
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            104,
            72,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
    }
    store.invalidate_geometry();
    assert_eq!(
        store.navigate(Motion::Down, false).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    let start = Instant::now();
    let shaped = draw(hwnd, &line, &store)?;
    println!("65536 units moved through flush {:?}", start.elapsed());
    assert_eq!(shaped, 0, "move rebuilt the text layout");
    let mut expected = old;
    unsafe {
        OffsetRect(&mut expected, 64, 32).ok()?;
    }
    assert_eq!(query(&binding, glyph)?, (expected, false, hit));
    assert!(before == sample(hwnd, RECTANGLE)?);
    let taller = RECT {
        bottom: 132,
        ..RECTANGLE
    };
    store.invalidate_geometry();
    assert_eq!(line.draw(&store, taller, 96, 0)?, 0);
    assert_eq!(query(&binding, glyph)?, (expected, false, hit));
    let narrower = RECT {
        right: 345,
        ..taller
    };
    for (area, dpi) in [(narrower, 96), (narrower, 144)] {
        store.invalidate_geometry();
        assert_eq!(
            line.draw(&store, area, dpi, 0).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        assert_eq!(finish(hwnd, &line, &store, area, dpi)?, 1);
        assert_eq!(query(&binding, 2)?, (RECT::default(), true, None));
        assert_eq!(query(&binding, reading as i32)?.2, Some(reading as i32));
        // Request the caret after checking the scrolled view.
        store.select_span(2..2)?;
        line.paint_for_navigation(&store, area, dpi, Motion::Down)?;
        let placed = query(&binding, 2)?;
        assert_eq!(placed.2, Some(2));
        let fresh = Line::new()?;
        fresh.paint(&store, area, dpi)?;
        assert_eq!(query(&binding, 2)?, placed);
        store.reveal_span(reading..reading, true)?;
        draw_at(hwnd, &line, &store, area, dpi)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_font_change_retires_the_worker_reply() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    for text in ["text ".repeat(2000), "A 東京の電車と駅 ".repeat(1024)] {
        let (store, binding, line) = shown(hwnd, &text)?;
        store.insert("x")?;
        wait_for_reply(hwnd, &line, &store)?;
        // The old result has arrived but no paint has consumed it.
        store.invalidate_layout();
        assert_eq!(
            line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        assert_eq!(finish(hwnd, &line, &store, RECTANGLE, 96)?, 1);
        let placed = query(&binding, 2)?;
        store.clear_caret()?;
        let pixels = sample(hwnd, RECTANGLE)?;
        store.invalidate_layout();
        Line::new()?.paint(&store, RECTANGLE, 96)?;
        assert_eq!(query(&binding, 2)?, placed);
        store.clear_caret()?;
        assert!(pixels == sample(hwnd, RECTANGLE)?);
    }
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_history_releases_oversized_layouts() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let (store, _binding, line) = shown(hwnd, &"x".repeat(131073))?;
    store.insert("y")?;
    assert_eq!(draw(hwnd, &line, &store)?, 1);
    assert!(store.undo()?);
    assert_eq!(draw(hwnd, &line, &store)?, 1);
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_unwrapped_resize_keeps_the_line_and_reclips_the_visible_text() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = "Latin עברית كتب ".repeat(4096) + "🦊tail";
    let end = text.encode_utf16().count();
    let mut doc = Document::new(FIELD, 1, &text).unwrap();
    doc.select(end..end).unwrap();
    let store = Store::new(hwnd, doc);
    let binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    let narrow = RECT {
        right: 234,
        ..RECTANGLE
    };
    let last = end as i32 - 1;
    for dpi in [96, 144] {
        // Resize after the worker has finished but before accepting its result.
        let deadline = Instant::now() + Duration::from_secs(10);
        store.invalidate_geometry();
        for _ in 0..2 {
            assert_eq!(
                line.paint(&store, RECTANGLE, dpi).unwrap_err().code(),
                TS_E_NOLAYOUT
            );
            await_paint(hwnd, deadline)?;
        }
        let resize = |area| -> Result<_> {
            store.invalidate_geometry();
            let start = Instant::now();
            let (count, deferred) = match line.draw(&store, area, dpi, 0) {
                Err(e) if e.code() == TS_E_NOLAYOUT => {
                    (finish(hwnd, &line, &store, area, dpi)?, true)
                }
                result => (result?, false),
            };
            unsafe { GdiFlush().ok()? };
            Ok((count, deferred, start.elapsed()))
        };
        let (shaped, deferred, elapsed) = resize(narrow)?;
        println!("{dpi} DPI, width change with completed layout {elapsed:?}");
        assert_eq!(shaped, 1);
        assert_eq!(store.owned_caret()?.unwrap().right, narrow.right - 1);
        let edge = query(&binding, last)?;
        assert_eq!(edge.2, Some(last));
        let mut costs = Vec::new();
        let mut layouts = 0;
        for i in 0..24 {
            let area = if i % 2 == 0 { RECTANGLE } else { narrow };
            let (count, _, elapsed) = resize(area)?;
            layouts += count;
            if i >= 4 {
                costs.push(elapsed);
            }
            let mut expected = edge.0;
            unsafe { OffsetRect(&mut expected, area.right - narrow.right, 0).ok()? };
            assert_eq!(query(&binding, last)?, (expected, false, Some(last)));
            assert_eq!(store.owned_caret()?.unwrap().right, area.right - 1);
        }
        costs.sort_unstable();
        println!(
            "{dpi} DPI, {end} units, width through flush n=20 p50={:?} p95={:?} layouts={layouts}",
            costs[9], costs[18]
        );
        assert_eq!(layouts, 0, "width changed the unwrapped glyphs");
        assert!(!deferred, "lost the worker reply on resize");

        // Compare the selected tail with a fresh native layout at this width.
        store.navigate(Motion::Left, false)?;
        store.navigate(Motion::Right, true)?;
        let strip = RECT {
            left: narrow.right - 96,
            ..narrow
        };
        line.paint(&store, narrow, dpi)?;
        let selected = sample(hwnd, strip)?;
        let hit = query(&binding, last)?;
        assert_eq!(hit.2, Some(last));
        assert_eq!(store.selected_text()?, "l");
        store.invalidate_layout();
        Line::new()?.paint(&store, narrow, dpi)?;
        assert_eq!(query(&binding, last)?, hit);
        assert!(sample(hwnd, strip)? == selected);
        store.navigate(Motion::End, false)?;
    }
    Ok(())
}

fn wait_for_reply(hwnd: HWND, line: &Line, store: &Store) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    for _ in 0..2 {
        assert_eq!(
            line.paint(store, RECTANGLE, 96).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        await_paint(hwnd, deadline)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires a Windows desktop with a message queue"]
fn seeded_queued_motion_cannot_publish_an_intermediate_view() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    unsafe {
        // A hidden window receives no paint. Keep the test off screen
        // and leave the desktop's focus alone.
        SetWindowPos(
            hwnd,
            None,
            GetSystemMetrics(SM_XVIRTUALSCREEN) - 600,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )?;
        UpdateWindow(hwnd).ok()?;
    }
    let text = "a".repeat(8192) + "tail)";
    for multiline in [true, false] {
        let make = || {
            let mut doc = Document::new(FIELD, 1, &text).unwrap();
            doc.select(text.len()..text.len()).unwrap();
            if multiline {
                Store::multiline(hwnd, doc)
            } else {
                Store::new(hwnd, doc)
            }
        };
        let motion = if multiline {
            Motion::LineStart
        } else {
            Motion::Left
        };
        let expected = make();
        Line::new()?.paint(&expected, RECTANGLE, 96)?;
        expected.navigate(motion, false)?;
        let actual = make();
        let line = Line::interactive(hwnd)?;
        wait_for_reply(hwnd, &line, &actual)?;
        line.prepare_for_key(&actual, RECTANGLE, 96, motion, true)?;
        assert!(actual.painted_selection().is_none());
        actual.navigate(motion, false)?;
        assert!(actual.painted_selection().is_none());
        assert!(actual.edit_target() == expected.edit_target());
        assert_eq!(actual.selection_bounds().unwrap_err().code(), TS_E_NOLAYOUT);
        assert_eq!(
            actual.navigate(Motion::PageUp, false).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        assert_eq!(line.draw(&actual, RECTANGLE, 96, 0)?, 0);
        actual.selection_bounds()?;
        let at = actual.caret_offset();
        assert_eq!(actual.painted_selection(), Some((at..at, at)));

        // A text service can turn a selection around without editing the text.
        actual.navigate(Motion::Home, true)?;
        assert!(actual.painted_selection().is_none());
        line.paint(&actual, RECTANGLE, 96)?;
        assert_eq!(actual.painted_selection(), Some((0..at, 0)));
        actual.select_span(0..at)?;
        assert!(actual.painted_selection().is_none());
        line.paint(&actual, RECTANGLE, 96)?;
        assert_eq!(actual.painted_selection(), Some((0..at, at)));
        actual.invalidate_geometry();
        assert!(actual.painted_selection().is_none());
    }
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_pending_neighbor_survives_an_unrelated_edit() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let long = format!("W{}W", "Latin עברית كتب ".repeat(4096));
    let units = long.encode_utf16().count();
    let mut waited = false;
    for before in [true, false] {
        let (text, short) = if before {
            (format!("{long}\r\nabc"), units + 2)
        } else {
            (format!("abc\r\n{long}"), 0)
        };
        let mut doc = Document::new(FIELD, 1, &text).unwrap();
        doc.select(short..short).unwrap();
        let store = Store::multiline(hwnd, doc);
        let binding = Binding::focus(&store)?;
        let line = Line::interactive(hwnd)?;
        wait_for_reply(hwnd, &line, &store)?;
        // The long paragraph is ready, but the document changes before paint.
        let start = Instant::now();
        store.insert("X🦊")?;
        let deferred = match line.paint(&store, RECTANGLE, 96) {
            Err(e) if e.code() == TS_E_NOLAYOUT => {
                finish(hwnd, &line, &store, RECTANGLE, 96)?;
                true
            }
            other => {
                other?;
                false
            }
        };
        unsafe { GdiFlush().ok()? };
        let elapsed = start.elapsed();
        println!("long paragraph before={before}, deferred={deferred}, edit to flush {elapsed:?}");
        let at = if before { units - 1 } else { 8 };
        let hit = query(&binding, at as i32)?;
        assert_eq!(hit.2, Some(at as i32));
        let caret = store.owned_caret()?.unwrap();
        let pixels = sample(hwnd, RECTANGLE)?;
        store.invalidate_layout();
        Line::new()?.paint(&store, RECTANGLE, 96)?;
        assert_eq!(query(&binding, at as i32)?, hit);
        assert_eq!(store.owned_caret()?, Some(caret));
        assert!(sample(hwnd, RECTANGLE)? == pixels);
        waited |= deferred;
    }
    assert!(!waited, "reshaped a completed, unchanged neighbor");
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_same_length_replacement_rejects_a_different_reply() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let mut doc = Document::new(FIELD, 1, &"A".repeat(8192)).unwrap();
    doc.select(0..1).unwrap();
    let store = Store::multiline(hwnd, doc);
    let line = Line::interactive(hwnd)?;
    wait_for_reply(hwnd, &line, &store)?;
    store.insert("W")?;
    assert_eq!(
        line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    finish(hwnd, &line, &store, RECTANGLE, 96)?;
    let pixels = sample(hwnd, RECTANGLE)?;
    store.invalidate_layout();
    Line::new()?.paint(&store, RECTANGLE, 96)?;
    assert!(sample(hwnd, RECTANGLE)? == pixels);
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_restoring_a_wrapped_view_preserves_undo() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let (store, binding, line) = shown(hwnd, &"Latin עברית كتب ".repeat(4096))?;
    let resize = |right, dpi| -> Result<_> {
        let area = RECT { right, ..RECTANGLE };
        store.invalidate_geometry();
        let start = Instant::now();
        let shaped = draw_at(hwnd, &line, &store, area, dpi)?;
        let elapsed = start.elapsed();
        let caret = store.owned_caret()?.unwrap();
        let hit = query(&binding, 2)?;
        assert_eq!(hit.2, Some(2));
        Ok((shaped, elapsed, (caret, hit, sample(hwnd, area)?)))
    };
    let (_, _, original) = resize(420, 96)?;
    // Keep the start and the last step of a drag, even across scales.
    assert_eq!(resize(342, 96)?.0, 1);
    let (count, _, middle) = resize(310, 96)?;
    assert_eq!(count, 1);
    let (count, _, narrow) = resize(248, 144)?;
    assert_eq!(count, 1);
    for (right, dpi, expected) in [
        (310, 96, &middle),
        (420, 96, &original),
        (248, 144, &narrow),
    ] {
        let (count, _, actual) = resize(right, dpi)?;
        assert_eq!(count, 0, "repeated layout at {right}");
        assert!(&actual == expected);
    }
    let mut cost = Vec::new();
    let mut layouts = 0;
    for i in 0..12 {
        let (right, dpi, expected) = if i % 2 == 0 {
            (420, 96, &original)
        } else {
            (248, 144, &narrow)
        };
        let (count, elapsed, actual) = resize(right, dpi)?;
        assert!(
            &actual == expected,
            "restored caret, TSF hit or pixels changed"
        );
        layouts += count;
        cost.push(elapsed);
    }
    println!("12 restores through flush {cost:?}, layouts={layouts}");
    assert_eq!(layouts, 0, "restoring the window repeated layout");

    assert_eq!(resize(420, 96)?.0, 0);
    binding.character(u16::from(b'Z'))?;
    assert_eq!(draw(hwnd, &line, &store)?, 1);
    assert_eq!(resize(248, 144)?.0, 1);
    // A resize must leave the start of the typing group available for Undo.
    assert_eq!(resize(420, 96)?.0, 1);
    assert!(store.undo()?);
    let (count, _, restored) = resize(420, 96)?;
    assert_eq!(count, 0, "a resize evicted the undo layout");
    assert!(restored == original);
    store.invalidate_layout();
    assert_eq!(resize(248, 144)?.0, 1);

    // Two copies of 65,537 units exceed the shared limit by two.
    drop(binding);
    let (store, _binding, line) = shown(hwnd, &"a".repeat(65_537))?;
    for (right, expected) in [(342, 1), (310, 1), (342, 1), (420, 0)] {
        let area = RECT { right, ..RECTANGLE };
        store.invalidate_geometry();
        assert_eq!(draw_at(hwnd, &line, &store, area, 96)?, expected);
    }
    Ok(())
}

#[test]
#[ignore = "requires a Windows desktop, without taking focus"]
fn seeded_restore_uses_the_logical_width_even_with_a_fixed_clip() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    let text = format!("東京{}W", "Latin עברית كتب ".repeat(512));
    let store = Store::multiline(hwnd, Document::new(FIELD, 1, &text).unwrap());
    store.enable_history();
    let line = Line::interactive(hwnd)?;
    let area = RECT {
        right: RECTANGLE.left + 191,
        ..RECTANGLE
    };
    let home = |width, fresh| -> Result<_> {
        store.set_wrap_width(width)?;
        store.navigate(Motion::End, false)?;
        if fresh {
            line.paint_for_navigation(&store, area, 120, Motion::LineStart)?;
        } else {
            let draw = line.draw(&store, area, 120, 0);
            assert!(
                matches!(draw, Ok(0)),
                "restoring {width} DIPs returned {draw:?}"
            );
        }
        store.navigate(Motion::LineStart, false)?;
        Ok(store.edit_target().unwrap())
    };
    let wide = home(153, true)?;
    let narrow = home(152, true)?;
    assert!(wide != narrow);
    let smallest = home(151, true)?;
    assert!(home(152, false)? == narrow);
    assert!(home(153, false)? == wide);
    assert!(home(151, false)? == smallest);
    assert!(home(153, false)? == wide);
    assert!(home(152, false)? == narrow);

    // A hidden window can have no destination pixels on a private desktop.
    // Its first visible paint must still copy the fully rendered field.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        UpdateWindow(hwnd).ok()?;
    }
    assert_eq!(line.draw(&store, area, 120, 0)?, 0);
    let first = pixels_across(hwnd, area, 191)?;
    store.invalidate_layout();
    Line::new()?.paint(&store, area, 120)?;
    let fresh = pixels_across(hwnd, area, 191)?;
    assert!(fresh.windows(2).any(|p| p[0] != p[1]), "blank reference");
    assert!(first == fresh, "missing ink on the first visible paint");

    store.invalidate_layout();
    store.set_wrap_width(153)?;
    assert_eq!(
        line.paint(&store, area, 120).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    Ok(())
}

#[test]
#[ignore = "needs an interactive Windows desktop with TSF"]
fn seeded_visible_edit_does_not_wait_for_an_offscreen_paragraph() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let long = "Latin עברית كتب ".repeat(4096);
    for (dpi, pitch, rows) in [(96, 22, 5), (120, 28, 4), (144, 33, 3), (192, 44, 2)] {
        let area = RECT {
            bottom: RECTANGLE.top + rows * pitch,
            ..RECTANGLE
        };
        let short = vec!["abc"; rows as usize].join("\r\n");
        for before in [false, true] {
            let (text, at) = if before {
                (
                    format!("{long}\r\n{short}"),
                    long.encode_utf16().count() + short.len(),
                )
            } else {
                (format!("{short}\r\n{long}"), 1)
            };
            let make = || {
                let mut doc = Document::new(FIELD, 1, &text).unwrap();
                doc.select(at..at).unwrap();
                Store::multiline(hwnd, doc)
            };
            let store = make();
            let binding = Binding::focus(&store)?;
            let line = Line::interactive(hwnd)?;
            let start = Instant::now();
            assert_eq!(line.draw(&store, area, dpi, 0)?, rows as usize);
            store.navigate(Motion::LineStart, false)?;
            let inserted = store.selection().start;
            store.insert("X")?;
            assert_eq!(line.draw(&store, area, dpi, 0)?, 1);
            unsafe { GdiFlush().ok()? };
            println!(
                "offscreen before={before} dpi={dpi} to flush {:?}",
                start.elapsed()
            );
            let hit = query(&binding, inserted as i32)?;
            assert_eq!((hit.1, hit.2), (false, Some(inserted as i32)));
            let pixels = sample(hwnd, area)?;
            let caret = store.owned_caret()?.unwrap();
            let reference = Line::new()?;
            let fresh = make();
            reference.paint(&fresh, area, dpi)?;
            fresh.navigate(Motion::LineStart, false)?;
            assert_eq!(fresh.selection().start, inserted);
            fresh.insert("X")?;
            reference.paint(&fresh, area, dpi)?;
            assert_eq!(fresh.owned_caret()?, Some(caret));
            assert!(sample(hwnd, area)? == pixels);

            let taller = RECT {
                bottom: area.bottom + 1,
                ..area
            };
            let result = line.paint(&store, taller, dpi);
            assert_eq!(result.unwrap_err().code(), TS_E_NOLAYOUT);
            assert!(store.owned_caret()?.is_none());
            assert_eq!(finish(hwnd, &line, &store, taller, dpi)?, 1);
            let pixels = sample(hwnd, taller)?;
            let caret = store.owned_caret()?;
            reference.paint(&fresh, taller, dpi)?;
            assert_eq!(fresh.owned_caret()?, caret);
            assert!(sample(hwnd, taller)? == pixels);

            // Hide the long paragraph, edit a short line, then scroll back.
            let edge = if before { Motion::End } else { Motion::Home };
            for s in [&store, &fresh] {
                s.navigate(edge, false)?;
                s.insert("Z")?;
            }
            assert_eq!(line.draw(&store, area, dpi, 0)?, 1);
            reference.paint(&fresh, area, dpi)?;
            let scroll = if before { -1 } else { 1 };
            assert_eq!(line.draw(&store, area, dpi, scroll)?, 0);
            let pixels = sample(hwnd, area)?;
            reference.draw(&fresh, area, dpi, scroll)?;
            assert!(sample(hwnd, area)? == pixels);
        }
    }
    Ok(())
}

#[test]
#[ignore = "needs an interactive Windows desktop"]
fn seeded_movement_can_enter_an_unmeasured_neighbor() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let mut origin = POINT {
        x: RECTANGLE.left + 1,
        y: RECTANGLE.top,
    };
    unsafe { ClientToScreen(hwnd, &mut origin).ok()? };
    let plain = "abc\ndef\nghi\njkl\nmno";
    // Down from column zero needs the direction at the destination.
    for (above, short, prefix, early) in [
        (true, plain, "(W", false),
        (false, plain, "(W", true),
        (false, plain, "(א", false),
        (false, "\u{202e}abc\ndef\nghi\njkl\nmno", "(W", true),
        (false, plain, "(W\u{202e}", false),
    ] {
        let count = short.encode_utf16().count();
        let long = format!("{prefix}{}", "W".repeat(8190));
        let units = long.encode_utf16().count();
        let (text, at, arrow, y) = if above {
            (format!("{long}\n{short}"), units + count, Motion::Up, -11)
        } else {
            (format!("{short}\n{long}"), 0, Motion::Down, 121)
        };
        let make = || {
            let mut doc = Document::new(FIELD, 1, &text).unwrap();
            doc.select(at..at).unwrap();
            Store::multiline(hwnd, doc)
        };
        let point = |offset| {
            Motion::ScreenPoint(POINT {
                x: origin.x,
                y: origin.y + offset,
            })
        };
        // A partially clipped short row can occupy part of the margin.
        for (motion, clip) in [(arrow, 0), (point(y), 0), (point(y), 9)] {
            let area = RECT {
                bottom: RECTANGLE.bottom - clip,
                ..RECTANGLE
            };
            let store = make();
            let fresh = make();
            let line = Line::interactive(hwnd)?;
            let reference = Line::new()?;
            line.paint(&store, area, 96)?;
            reference.paint(&fresh, area, 96)?;
            for s in [&store, &fresh] {
                s.navigate(point(if above { 11 } else { 99 }), false)?;
            }
            let old = store.edit_target();
            let moved = store.navigate(motion, true);
            if early && matches!(motion, Motion::Down) {
                moved?;
            } else {
                assert_eq!(moved.unwrap_err().code(), TS_E_NOLAYOUT);
                assert!(store.edit_target() == old);
                line.paint_for_navigation(&store, area, 96, motion)?;
                store.navigate(motion, true)?;
            }
            fresh.navigate(motion, true)?;
            assert!(store.edit_target() == fresh.edit_target());
            let selected = store.selection();
            assert!(if above {
                selected.start < units
            } else {
                selected.end > count
            });
        }
    }
    Ok(())
}

#[test]
#[ignore = "needs an interactive Windows desktop"]
fn seeded_queued_keys_load_only_the_neighbor_they_enter() -> Result<()> {
    use Motion::*;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let mut origin = POINT {
        x: RECTANGLE.left,
        y: RECTANGLE.top,
    };
    unsafe { ClientToScreen(hwnd, &mut origin).ok()? };
    let first = 8193;
    let short = "abc\ndef\nghi\njkl\nmno";
    // Both edges need a visual hit even for a horizontal arrow.
    let text = format!("{}א\n{short}\nא{}", "W".repeat(first - 2), "N".repeat(8191));
    let make = || {
        let mut doc = Document::new(FIELD, 1, &text).unwrap();
        let at = first + short.len();
        doc.select(at..at).unwrap();
        Store::multiline(hwnd, doc)
    };
    let edge = |above| {
        ScreenPoint(POINT {
            x: origin.x + if above { 1 } else { 200 },
            y: origin.y + if above { 11 } else { 99 },
        })
    };
    for motion in [Up, Down, Left, Right, PageUp, PageDown] {
        let above = matches!(motion, Up | Left | PageUp);
        let store = make();
        let line = Line::interactive(hwnd)?;
        let reference = make();
        Line::new()?.paint(&reference, RECTANGLE, 96)?;
        line.paint(&store, RECTANGLE, 96)?;
        for s in [&store, &reference] {
            s.navigate(edge(above), false)?;
        }
        reference.navigate(motion, true)?;
        let old = store.edit_target();
        assert_eq!(
            store.navigate(motion, true).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        let prepare = || line.prepare_for_key(&store, RECTANGLE, 96, motion, false);
        let mut result = prepare();
        assert!(result.is_err(), "key blocked for the missing layout");
        while let Err(err) = result {
            assert_eq!(err.code(), TS_E_NOLAYOUT);
            assert!(store.edit_target() == old);
            assert!(store.owned_caret()?.is_none());
            assert_eq!(store.selection_bounds().unwrap_err().code(), TS_E_NOLAYOUT);
            assert!(Instant::now() < deadline, "key layout did not converge");
            await_paint(hwnd, deadline)?;
            result = prepare();
        }
        assert!(store.edit_target() == old);
        store.navigate(motion, true)?;
        assert!(store.edit_target() == reference.edit_target());
        store.navigate(edge(!above), false)?;
        let other = if above { Down } else { Up };
        assert_eq!(
            store.navigate(other, true).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
    }
    Ok(())
}
