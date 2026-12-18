use super::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn caret(hwnd: HWND) -> Result<POINT> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, None), &mut info)?;
        assert_eq!(info.hwndCaret, hwnd);
        let mut point = POINT {
            x: info.rcCaret.left,
            y: info.rcCaret.top,
        };
        ClientToScreen(hwnd, &mut point).ok()?;
        Ok(point)
    }
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_horizontal_arrows_follow_ink_through_a_reversed_run() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let line = Line::new()?;
    for text in ["ab אבג CD", "ab كتب CD"] {
        let store = Store::multiline(hwnd, Document::new(FIELD, 1, text).unwrap());
        let binding = Binding::focus(&store)?;
        line.paint(&store, RECTANGLE, 96)?;
        let first = query(&binding, 3)?.0;
        let last = query(&binding, 5)?.0;
        assert!(last.right <= first.left);
        let origin = caret(hwnd)?;
        let mut stops = vec![origin.x];
        for _ in 0..9 {
            store.navigate(Motion::Right, false)?;
            line.paint(&store, RECTANGLE, 96)?;
            let next = caret(hwnd)?;
            assert_eq!(next.y, origin.y);
            stops.push(next.x);
        }
        assert!(stops.windows(2).all(|s| s[0] < s[1]), "{text} {stops:?}");
        assert!((stops[3] - last.left).abs() <= 1);
        assert!((stops[6] - first.right).abs() <= 1);
        for &x in stops.iter().rev().skip(1) {
            store.navigate(Motion::Left, false)?;
            line.paint(&store, RECTANGLE, 96)?;
            assert_eq!(caret(hwnd)?.x, x);
        }
        store.navigate(
            Motion::ScreenPoint(POINT {
                x: first.left + 1,
                y: first.top + 6,
            }),
            false,
        )?;
        assert_eq!(store.selection(), 4..4);
        store.navigate(Motion::Right, true)?;
        assert_eq!(store.selection(), 3..4);
        store.delete(false)?;
        let edit = store.take_edits().pop().unwrap();
        assert_eq!(edit.replaced, 3..4);
        line.paint(&store, RECTANGLE, 96)?;
        assert!(query(&binding, 4)?.0.left < query(&binding, 3)?.0.left);
    }
    Ok(())
}

#[test]
#[ignore = "measure native wrapping and painting on the dedicated desktop"]
fn seeded_long_paragraph_keeps_its_context_and_clips_to_the_view() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let line = Line::new()?;
    for units in [2048, 16384, 65536] {
        let chunk = "visit אבג books كتب again. ";
        let text: String = chunk.chars().cycle().take(units).collect();
        let mut doc = Document::new(FIELD, 1, &text).unwrap();
        let at = units / 2 / chunk.chars().count() * chunk.chars().count();
        doc.select(at..at + 1).unwrap();
        let store = Store::multiline(hwnd, doc);
        let binding = Binding::focus(&store)?;
        let area = RECTANGLE;
        let cold = Instant::now();
        assert_eq!(line.draw(&store, area, 96, 0)?, 1);
        let cold = cold.elapsed();
        assert_eq!(query(&binding, 0)?, (RECT::default(), true, None));
        let (rect, _, hit) = query(&binding, at as i32)?;
        assert_eq!(hit, Some(at as i32));
        let redraw = Instant::now();
        for _ in 0..5 {
            assert_eq!(line.draw(&store, area, 96, 0)?, 0);
        }
        let redraw = redraw.elapsed() / 5;
        let start = Instant::now();
        store.insert("W")?;
        assert_eq!(line.draw(&store, area, 96, 0)?, 1);
        let edited = start.elapsed();
        println!("{units} units cold {cold:?}, cached {redraw:?}, edit {edited:?}");
        assert!(query(&binding, at as i32)?.0.right > rect.left);
        // Stay inside the first Latin word, away from a direction change.
        let origin = caret(hwnd)?;
        let mut moves = Vec::with_capacity(100);
        for i in 0..110 {
            let right = i % 2 == 0;
            let motion = if right { Motion::Right } else { Motion::Left };
            let start = Instant::now();
            store.navigate(motion, false)?;
            assert_eq!(line.draw(&store, area, 96, 0)?, 0);
            unsafe { GdiFlush().ok()? };
            let elapsed = start.elapsed();
            let to = at + if right { 2 } else { 1 };
            assert_eq!(store.selection(), to..to);
            let pos = caret(hwnd)?;
            assert_eq!(pos.y, origin.y);
            if right {
                assert!(pos.x > origin.x);
            } else {
                assert_eq!(pos.x, origin.x);
            }
            if i >= 10 {
                moves.push(elapsed);
            }
        }
        moves.sort_unstable();
        println!(
            "{units} units, arrow through flush, n=100 p50={:?} p95={:?}",
            moves[49], moves[94]
        );
        let changed = sample(hwnd, area)?;
        store.invalidate_layout();
        line.paint(&store, area, 96)?;
        assert!(sample(hwnd, area)? == changed);
    }
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_selection_crosses_one_grapheme_at_a_bidi_boundary() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let line = Line::new()?;
    let text = "ab א\u{5b0}בג CD";
    let store = Store::multiline(hwnd, Document::new(FIELD, 1, text).unwrap());
    store.enable_history();
    let binding = Binding::focus(&store)?;
    line.paint(&store, RECTANGLE, 96)?;
    for _ in 0..3 {
        store.navigate(Motion::Right, false)?;
    }
    let left = query(&binding, 6)?.0.left;
    let right = query(&binding, 3)?.0.right;
    let paint = || line.paint(&store, RECTANGLE, 96);
    paint()?;
    assert!((caret(hwnd)?.x - left).abs() <= 1);
    for expected in [6..7, 5..7, 3..7] {
        store.navigate(Motion::Right, true)?;
        assert_eq!(store.selection(), expected);
    }
    paint()?;
    let marked = sample(hwnd, RECTANGLE)?;
    store.navigate(Motion::Left, false)?;
    paint()?;
    assert!((caret(hwnd)?.x - left).abs() <= 1);
    assert!(sample(hwnd, RECTANGLE)? != marked);
    for _ in 0..3 {
        store.navigate(Motion::Right, true)?;
    }
    store.navigate(Motion::Right, false)?;
    paint()?;
    assert!((caret(hwnd)?.x - right).abs() <= 1);
    store.navigate(Motion::Left, true)?;
    assert_eq!(store.selection(), 3..5);
    assert_eq!(store.selected_text()?, "א\u{5b0}");
    store.insert("X")?;
    paint()?;
    assert!(store.undo()?);
    paint()?;
    assert_eq!(store.selection(), 3..5);
    assert_eq!(store.selected_text()?, "א\u{5b0}");
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_pure_rtl_edges_cross_a_hard_break_only_once() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let line = Line::new()?;
    let text = "אבג\r\nكتب";
    let store = Store::multiline(hwnd, Document::new(FIELD, 1, text).unwrap());
    let binding = Binding::focus(&store)?;
    line.paint(&store, RECTANGLE, 96)?;
    let r = query(&binding, 2)?.0;
    store.navigate(
        Motion::ScreenPoint(POINT {
            x: r.left + 1,
            y: r.top + 6,
        }),
        false,
    )?;
    assert_eq!(store.selection(), 3..3);
    let mut places = Vec::new();
    for index in [3, 2, 1, 0, 8, 7, 6, 5, 5] {
        assert_eq!(store.selection(), index..index);
        line.paint(&store, RECTANGLE, 96)?;
        places.push(caret(hwnd)?);
        store.navigate(Motion::Right, false)?;
    }
    assert!(places[4].y > places[3].y);
    for expected in places[..7].iter().rev() {
        store.navigate(Motion::Left, false)?;
        line.paint(&store, RECTANGLE, 96)?;
        assert_eq!(&caret(hwnd)?, expected);
    }
    Ok(())
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_wrapped_edge_arrows_match_the_painted_selection() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let reference = Line::new()?;
    let body = "Latin עברית كتب ".repeat(512);
    for (start, tail) in [
        ("W", "tail"),
        (" ", " "),
        ("  א", "א  "),
        (" 🦊", "end "),
        ("⚕א", "א✈️"),
        ("𠀀", "𠀀"),
        ("🦊", "🦊"),
        ("🇺🇦", "🇬🇧"),
        ("👍🏾", "❤️"),
        ("👩‍🚒", "👨‍👩‍👧‍👦"),
        ("e\u{301}", "e\u{301}"),
        ("#42", "Done."),
        ("5km", "v2.0"),
        ("(cat", "end)"),
        ("[42]", "x{})"),
        ("東京", "東京"),
        ("かな", "カナ"),
        ("été", "имя"),
        ("Ελλάδα", "έ"),
        ("『文", "文』"),
        ("文字！", "本当？"),
        ("「東", "句点。"),
        ("[A אב", "א (foo)"),
    ] {
        let paragraph = format!("{start}{body}{tail}");
        let inner = format!("before\r\n{paragraph}\r\nafter");
        for (text, first) in [(&paragraph, 0), (&inner, 8)] {
            let end = first + paragraph.encode_utf16().count();
            for (dpi, width) in [(96, 18), (120, 149), (144, 320), (192, 406)] {
                let area = RECT {
                    right: RECTANGLE.left + width,
                    ..RECTANGLE
                };
                for (point, motion) in [(first, Motion::Right), (end, Motion::Left)] {
                    let document = || {
                        let mut doc = Document::new(FIELD, 1, text).unwrap();
                        doc.select(point..point).unwrap();
                        Store::multiline(hwnd, doc)
                    };
                    for extend in [false, true] {
                        let expected = document();
                        reference.paint(&expected, area, dpi)?;
                        expected.navigate(motion, extend)?;
                        let actual = document();
                        let line = Line::interactive(hwnd)?;
                        assert_eq!(
                            line.paint(&actual, area, dpi).unwrap_err().code(),
                            TS_E_NOLAYOUT
                        );
                        actual.navigate(motion, extend).unwrap_or_else(|error| {
                            panic!("{start} … {tail}, {dpi} DPI at {point}: {error:?}")
                        });
                        assert!(
                            actual.edit_target() == expected.edit_target(),
                            "{start} … {tail}, {dpi} DPI at {point}"
                        );
                        assert_eq!(actual.selection_bounds().unwrap_err().code(), TS_E_NOLAYOUT);
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "run on a signed-in Windows desktop"]
fn seeded_pending_arrows_check_the_active_paragraph() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let reference = Line::new()?;
    let body = "Latin עברית كتب ".repeat(256);
    for (nl, dpi) in [("\n", 96), ("\r\n", 120), ("\n", 144), ("\r\n", 192)] {
        let first = format!("\u{202e}🦊{body}X");
        let prefix = format!("{first}{nl}{body}");
        let word = prefix.encode_utf16().count();
        let middle = format!("{prefix}draft🦊");
        let end = middle.encode_utf16().count();
        let text = format!("{middle}{nl}\u{2067}{body}Z");
        for (range, motion, extend) in [
            (word..word, Motion::Right, true),
            (end..end, Motion::Left, false),
            (word..word + 5, Motion::Left, false),
            (word..word + 5, Motion::Right, false),
        ] {
            let store = || {
                let mut doc = Document::new(FIELD, 1, &text).unwrap();
                doc.select(range.clone()).unwrap();
                Store::multiline(hwnd, doc)
            };
            let actual = store();
            let expected = store();
            let line = Line::interactive(hwnd)?;
            assert_eq!(
                line.paint(&actual, RECTANGLE, dpi).unwrap_err().code(),
                TS_E_NOLAYOUT
            );
            reference.paint(&expected, RECTANGLE, dpi)?;
            expected.navigate(motion, extend)?;
            actual
                .navigate(motion, extend)
                .unwrap_or_else(|e| panic!("pending movement at {range:?}, {dpi} DPI: {e:?}"));
            assert!(actual.edit_target() == expected.edit_target());
            assert_eq!(actual.selection_bounds().unwrap_err().code(), TS_E_NOLAYOUT);

            // Moving the caret changes paragraphs without changing the revision.
            for stop in [first.encode_utf16().count(), text.encode_utf16().count()] {
                for selection in [stop..stop, stop - 1..stop] {
                    actual.select_span(selection)?;
                    let target = actual.edit_target();
                    assert_eq!(
                        actual.navigate(Motion::Left, false).unwrap_err().code(),
                        TS_E_NOLAYOUT
                    );
                    assert!(actual.edit_target() == target);
                }
            }

            actual.select_span(word..word)?;
            actual.insert("\u{202e}")?;
            let target = actual.edit_target();
            assert_eq!(
                actual.navigate(Motion::Right, false).unwrap_err().code(),
                TS_E_NOLAYOUT
            );
            assert!(actual.edit_target() == target);
        }
    }
    Ok(())
}

#[test]
#[ignore = "run on a signed-in Windows desktop"]
fn seeded_pending_arrow_follows_the_caret_side() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let reference = Line::new()?;
    let body = "Latin עברית كتب ".repeat(256);
    for (prefix, word, rtl) in [
        ("ta", "il", false),
        ("אב", "Greek", false),
        ("كتب", "Αθήνα", false),
        ("א", "Київ", false),
        ("A", "東京", false),
        ("A", "𠮷い", false),
        ("e\u{301}", "x", false),
        ("x", "école", false),
        ("x", "e\u{301}cole", false),
        ("b", "e\u{301}", false),
        ("א", "𠮷\u{e0100}い", false),
        ("\u{2067}", "α\u{313}\u{301}λφα\u{2069}", false),
        ("א", "и\u{306}", false),
        ("A", "か\u{3099}く", false),
        ("A", "ס\u{5b5}פ\u{5b6}ר", true),
        ("\u{2066}", "ك\u{64f}تب\u{2069}", true),
        ("ب", "ل\u{64e}ا", true),
        ("\u{600}a", "b", false),
        ("o", "ffice", false),
        ("ab", "אב", true),
        ("a(", "א", true),
        ("A", "كتب", true),
        ("ب", "لا", true),
        ("\u{2067}123\u{2069}", "draft", false),
        ("\u{2066}🦊\u{2069} ", "שלום", true),
        ("\u{2068}", "كتب\u{2069}", true),
        ("\u{2067}", "AB!", false),
        ("\u{2066}X\u{2067}", "𠮷い\u{2069}\u{2069}", false),
        ("\u{2067}אב", "cd", false),
        ("\u{202b}", "AB\u{202c}", false),
        ("\u{202a}", "בית\u{202c}", true),
    ] {
        let text = format!("{body}{prefix}{word}");
        let start = body.encode_utf16().count() + prefix.encode_utf16().count();
        let (step, back) = if rtl {
            (Motion::Left, Motion::Right)
        } else {
            (Motion::Right, Motion::Left)
        };
        for (wrapped, dpi, width) in [
            (true, 96, 6),
            (true, 120, 31),
            (true, 144, 201),
            (true, 192, 406),
            (false, 96, 320),
        ] {
            let area = RECT {
                right: RECTANGLE.left + width,
                ..RECTANGLE
            };
            let store = || {
                let mut doc = Document::new(FIELD, 1, &text).unwrap();
                doc.select(start..start).unwrap();
                Store::open(hwnd, doc, wrapped, None)
            };
            for extend in [false, true] {
                let actual = store();
                let expected = store();
                let line = Line::interactive(hwnd)?;
                assert_eq!(
                    line.paint(&actual, area, dpi).unwrap_err().code(),
                    TS_E_NOLAYOUT
                );
                for (motion, other) in [(step, back), (back, step)] {
                    reference.paint(&expected, area, dpi)?;
                    if wrapped {
                        let target = actual.edit_target();
                        assert_eq!(
                            actual.navigate(other, extend).unwrap_err().code(),
                            TS_E_NOLAYOUT
                        );
                        assert!(actual.edit_target() == target);
                    }
                    expected.navigate(motion, extend)?;
                    actual.navigate(motion, extend).unwrap_or_else(|e| {
                        panic!("{prefix}|{word}, {dpi}, wrapped={wrapped}: {e:?}")
                    });
                    assert!(
                        actual.edit_target() == expected.edit_target(),
                        "{prefix}|{word}, {dpi}, wrapped={wrapped}, extend={extend}"
                    );
                    assert_eq!(actual.selection_bounds().unwrap_err().code(), TS_E_NOLAYOUT);
                }
                assert_eq!(actual.selection(), start..start);
                if word == "AB!" {
                    // The cached answer for A cannot resolve ! or order AB.
                    for range in [start + 3..start + 3, start..start + 2] {
                        actual.select_span(range)?;
                        let target = actual.edit_target();
                        assert_eq!(
                            actual.navigate(Motion::Left, false).unwrap_err().code(),
                            TS_E_NOLAYOUT
                        );
                        assert!(actual.edit_target() == target);
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "run on a signed-in Windows desktop"]
fn seeded_pending_collapse_follows_visual_order() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let reference = Line::new()?;
    let body = "Latin עברית كتب ".repeat(256);
    for (prefix, selected, suffix, early) in [
        ("אב", "Word אב", "ג", true),
        ("אב", "גדה ة東京", "", true),
        ("", "Αθήνα 🦊 ירושלים", " ", true),
        ("", "صنعاء Київ", "!", true),
        ("", "e\u{301}", " ", true),
        ("o", "f", "fice", true),
        ("", "𠮷い", "", true),
        ("", "𠮷 ", "", true),
        ("ta", "i", "l", true),
        ("tai", "l", "", true),
        ("", "אבג", "", false),
        ("", "كتب", "", false),
        ("", " \u{200e}", " ", false),
        ("\u{202e}", "AB", "\u{202c}", false),
        ("\u{2067}", "AB", "\u{2069}", false),
        ("\u{2028}", "AB", "", false),
        ("", "AB\r", "\nnext", false),
    ] {
        let before = format!("{body}{prefix}");
        let text = format!("{before}{selected}{suffix}");
        let start = before.encode_utf16().count();
        let range = start..start + selected.encode_utf16().count();
        for (dpi, width) in [(96, 18), (120, 149), (144, 320), (192, 406)] {
            let area = RECT {
                right: RECTANGLE.left + width,
                ..RECTANGLE
            };
            for wrapped in [true, false] {
                if !wrapped && text.contains('\n') {
                    continue;
                }
                let store = || {
                    let mut doc = Document::new(FIELD, 1, &text).unwrap();
                    doc.select(range.clone()).unwrap();
                    Store::open(hwnd, doc, wrapped, None)
                };
                for motion in [Motion::Left, Motion::Right] {
                    let actual = store();
                    let line = Line::interactive(hwnd)?;
                    assert_eq!(
                        line.paint(&actual, area, dpi).unwrap_err().code(),
                        TS_E_NOLAYOUT
                    );
                    let result = actual.navigate(motion, false);
                    if early {
                        result.unwrap_or_else(|e| {
                            panic!("{selected:?}, {dpi}, wrapped={wrapped}: {e:?}")
                        });
                        let expected = store();
                        reference.paint(&expected, area, dpi)?;
                        expected.navigate(motion, false)?;
                        let at = if matches!(motion, Motion::Right) {
                            range.end
                        } else {
                            range.start
                        };
                        assert_eq!(
                            expected.selection(),
                            at..at,
                            "{selected:?}, {dpi}, wrapped={wrapped}"
                        );
                        assert!(
                            actual.edit_target() == expected.edit_target(),
                            "{selected:?}, {dpi}, wrapped={wrapped}"
                        );
                    } else {
                        assert_eq!(result.unwrap_err().code(), TS_E_NOLAYOUT, "{selected:?}");
                        assert_eq!(actual.selection(), range);
                    }
                    assert_eq!(actual.selection_bounds().unwrap_err().code(), TS_E_NOLAYOUT);
                }
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_emergency_wrap_never_selects_part_of_an_emoji() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let line = Line::new()?;
    let body = "Latin עברית كتب ".repeat(32);
    for symbol in ["👨‍👩‍👧‍👦", "1️⃣"] {
        let prefix = format!("{symbol} {body} ");
        let start = prefix.encode_utf16().count();
        let text = format!("{prefix}{symbol}");
        for (width, dpi) in [(6, 96), (8, 120), (9, 144), (12, 192), (406, 96)] {
            let area = RECT {
                right: RECTANGLE.left + width,
                ..RECTANGLE
            };
            let mut doc = Document::new(FIELD, 1, &text).unwrap();
            let end = doc.units();
            let stops: Vec<_> = doc.grapheme_starts().chain([end]).collect();
            doc.select(end..end).unwrap();
            let store = Store::multiline(hwnd, doc);
            line.paint(&store, area, dpi)?;
            let mut point = POINT {
                x: area.left,
                y: area.top,
            };
            unsafe { ClientToScreen(hwnd, &mut point).ok()? };
            let check = |motion| -> Result<()> {
                store.navigate(Motion::End, false)?;
                store.navigate(motion, true)?;
                let range = store.selection();
                assert!(
                    range.end == end && stops.binary_search(&range.start).is_ok(),
                    "{symbol} at width {width} and {dpi} DPI, {range:?}"
                );
                Ok(())
            };
            for x in 0..width {
                for y in (0..area.bottom - area.top).step_by(4) {
                    check(Motion::ScreenPoint(POINT {
                        x: point.x + x,
                        y: point.y + y,
                    }))?;
                }
            }
            for motion in [Motion::LineStart, Motion::LineEnd, Motion::Up, Motion::Left] {
                check(motion)?;
            }
            assert_eq!(store.selection(), start..end);
            store.insert("X")?;
            assert_eq!(store.value()?, format!("{prefix}X"));
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a signed-in Windows desktop with TSF"]
fn seeded_distant_arrows_select_and_replace_one_grapheme() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let line = Line::new()?;
    let prefix = "The quick brown fox jumps over the lazy dog. ".repeat(37_000);
    let letters = ["W", "\u{200a}", "i", "🦊", "5", "e\u{301}", "Z"];
    for (units, dpi) in [
        (524_288, 144),
        (1_048_576, 192),
        (1_280_000, 120),
        (1_650_000, 144),
    ] {
        let mut text = prefix[..units].to_owned();
        let mut stops = vec![units];
        for letter in letters {
            text.push_str(letter);
            stops.push(stops.last().unwrap() + letter.encode_utf16().count());
        }
        let end = *stops.last().unwrap();
        let mut doc = Document::new(FIELD, 1, &text).unwrap();
        doc.select(end..end).unwrap();
        let store = Store::new(hwnd, doc);
        store.enable_history();
        let binding = Binding::focus(&store)?;
        let paint = || line.paint(&store, RECTANGLE, dpi);
        paint()?;
        let mut x = caret(hwnd)?.x;
        for right in [false, true] {
            for i in 1..stops.len() {
                let at = stops[if right { i } else { stops.len() - 1 - i }];
                store.navigate(if right { Motion::Right } else { Motion::Left }, false)?;
                assert_eq!(
                    store.selection(),
                    at..at,
                    "dpi {dpi}, right {right}, step {i}"
                );
                paint()?;
                let next = caret(hwnd)?.x;
                assert!(if right { next > x } else { next < x });
                x = next;
            }
        }
        store.navigate(Motion::Left, false)?;
        store.navigate(Motion::Left, true)?;
        let accent = end - 3..end - 1;
        assert_eq!(store.selection(), accent);
        assert_eq!(store.selected_text()?, "e\u{301}");
        paint()?;
        let visible = store.span_rects(accent.clone())?;
        assert_eq!(visible.len(), 1);
        store.insert("Q")?;
        paint()?;
        assert_eq!(store.selection(), end - 2..end - 2);
        assert_eq!(query(&binding, (end - 3) as i32)?.2, Some((end - 3) as i32));
        assert!(store.value()?.ends_with("5QZ"));
        assert!(store.undo()?);
        paint()?;
        assert_eq!(store.selection(), accent);
        assert_eq!(store.selected_text()?, "e\u{301}");
        assert_eq!(store.span_rects(accent.clone())?, visible);

        store.insert("a\u{200a}אבג\u{200a}b")?;
        paint()?;
        // From the leading edge of א, Right enters the second space.
        for (from, space) in [(1, 1), (2, 5)] {
            let at = accent.start + from;
            store.select_span(at..at)?;
            store.navigate(Motion::Right, true)?;
            let left = accent.start + space;
            assert_eq!(store.selection(), left..left + 1, "dpi {dpi}, from {from}");
            assert_eq!(store.caret_offset(), left + 1);
        }
        // A range client can put the caret on the leading edge of
        // any letter, even after the last key left a trailing caret.
        for at in units - 16..units {
            store.select_span(at..at)?;
            store.navigate(Motion::Right, true)?;
            assert_eq!(store.selection(), at..at + 1);
        }
    }
    Ok(())
}
