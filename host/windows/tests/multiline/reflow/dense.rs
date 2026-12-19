//! Compare interactive font fallback and native layout through selection and undo.
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_dense_paragraph_keeps_an_edit_while_shaping() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    focus(hwnd)?;
    cross_worker_threshold(hwnd)?;
    dense_typing(hwnd, &"ߞߊ߲ ".repeat(128), 96)?;
    for (phrase, count, dpi) in [
        ("සිංහල ", 128, 96),
        ("བོད་ཡིག་ ", 170, 120),
        ("ᠮᠣᠩᠭᠣᠯ ", 256, 144),
        ("ᨠᨡᨢᨣ ", 64, 192),
        ("𑀅𑀆𑀇𑀈 ", 32, 96),
        ("𖄀𖄁𖄂𖄃 ", 32, 144),
        ("𖼀𖼁𖼂𖼃 ", 32, 192),
        ("𞤀𞤁𞤂𞤃 ", 200, 192),
    ] {
        dense_typing(hwnd, &phrase.repeat(count), dpi)?;
    }
    dense_typing(hwnd, &"City ࡌࡀࡍࡃࡀ ".repeat(370), 192)?;
    typing(hwnd, &"Αθήνα תל אביב ".repeat(1800), 96, true)?;
    typing(hwnd, &"Київ بيروت ".repeat(1800), 192, true)?;
    dense_typing(hwnd, &"City ߞߊ߲ ".repeat(520), 96)?;
    dense_typing(hwnd, &"City ࡌࡀࡍࡃࡀ ".repeat(400), 120)?;
    dense_typing(hwnd, &"Name ࠀࠁࠂࠃ ".repeat(440), 144)?;
    typing(hwnd, &"ܫܠܡܐ مرحبا ".repeat(2048), 144, true)?;
    typing(hwnd, &"ދިވެހި عربي ".repeat(1500), 192, true)?;
    dense_typing(hwnd, &"محطة 東京 مدينة 新宿 عاصمة 品川 ".repeat(280), 96)?;
    dense_typing(hwnd, &"東京역 서울駅 南京駅 경로道 北駅 ".repeat(400), 192)?;
    dense_typing(
        hwnd,
        &"我在帮助打磨一个应用程序。希望它能帮助每个人。".repeat(212),
        96,
    )?;
    for dpi in [96, 120, 144, 192] {
        dense_typing(hwnd, &"Latin עברית كتب ".repeat(256), dpi)?;
        dense_typing(hwnd, &"ไทย 1 คน 2 เรา 3 ".repeat(420), dpi)?;
        dense_typing(
            hwnd,
            &"한국어 입력 테스트 가나다라마바사 아이오 ".repeat(310),
            dpi,
        )?;
        dense_typing(hwnd, &"👍👍🏾👍🏻❤️🎶🤝".repeat(80), dpi)?;
        dense_typing(hwnd, &"✈️❤️☝🏻☘️".repeat(120), dpi)?;
        dense_typing(hwnd, &"A 東京駅 B 新宿駅 C 品川駅 ".repeat(460), dpi)?;
        dense_typing(hwnd, &"GPU 렌더링 CPU 테스트 16 ms ".repeat(400), dpi)?;
        dense_typing(hwnd, &"A 東京駅 B 新宿駅 C 品川駅 ".repeat(90), dpi)?;
        dense_typing(hwnd, &"第1区 第2区 第3区 第4区 ".repeat(420), dpi)?;
        for phrase in [
            "1\u{200b}東京 2\u{200b}新宿 3\u{200b}品川 ",
            "1\u{2028}東京 2\u{2029}新宿 ",
            "Name 𠀀𠀁 City 𠀂𠀃 ",
            "Station ﾄｳｷｮｳ City ｼﾝｼﾞｭｸ ",
            "ከተማ City መንገድ Street ስም Name ",
        ] {
            dense_typing(hwnd, &phrase.repeat(400), dpi)?;
        }
        dense_typing(
            hwnd,
            &"नाम Name पता Address शहर City ईमेल Email ".repeat(160),
            dpi,
        )?;
        dense_typing(hwnd, &"A ภูเก็ต B กรุงเทพ C เชียงใหม่ ".repeat(200), dpi)?;
        dense_typing(hwnd, &"1호선 2호선 3호선 4호선 ".repeat(420), dpi)?;
        dense_typing(hwnd, &"GPU 렌더링 CPU 테스트 16 ms ".repeat(64), dpi)?;
        dense_typing(hwnd, &"불🔥떡🍡호랑이🐯콩🌱".repeat(90), dpi)?;
        dense_typing(hwnd, &"英🇬🇧日🇯🇵韓🇰🇷米🇺🇸".repeat(60), dpi)?;
        dense_typing(hwnd, &"🇨🇦🇯🇵🇺🇸🇨🇳🏴‍☠️".repeat(60), dpi)?;
    }
    dense_typing(hwnd, &"🇺🇦❤️🇬🇧❤️".repeat(450), 96)?;
    dense_typing(hwnd, &"👍👍🏾👍🏻❤️🎶🤝".repeat(400), 96)?;
    for dpi in [96, 120, 144, 192] {
        for (phrase, count) in [
            ("Latin עברית كتب ", 4096),
            ("第1区 第2区 第3区 第4区 ", 420),
            ("불🔥떡🍡호랑이🐯콩🌱", 500),
            ("young trees grow ", 4096),
        ] {
            typing(hwnd, &phrase.repeat(count), dpi, true)?;
        }
    }
    Ok(())
}

fn focus(hwnd: HWND) -> Result<()> {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetFocus(Some(hwnd));
        assert_eq!(GetFocus(), hwnd);
        UpdateWindow(hwnd).ok()?;
    }
    Ok(())
}

fn cross_worker_threshold(hwnd: HWND) -> Result<()> {
    let text = "W".repeat(4093) + "🦊";
    let mut doc = Document::new(FIELD, 1, &text).unwrap();
    doc.select(4095..4095).unwrap();
    let store = Store::multiline(hwnd, doc);
    store.enable_history();
    let binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    line.paint(&store, RECTANGLE, 96)?;
    let before = store.owned_caret()?.unwrap();
    let fox = store.track(Some(4093..4095))?;
    let bounds = store.span_rects(fox.range())?;
    assert!(!bounds.is_empty());
    binding.character(u16::from(b'X'))?;
    assert_eq!(
        line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    assert!(store.owned_caret()?.is_none());
    assert!(store.span_rects(fox.range())?.is_empty());
    let visible = store.visible_spans()?;
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0], 4096..4096);
    assert_eq!(store.selection_bounds().unwrap_err().code(), TS_E_NOLAYOUT);
    assert!(store.undo()?);
    line.paint(&store, RECTANGLE, 96)?;
    assert_eq!(store.owned_caret()?, Some(before));
    assert_eq!(store.span_rects(fox.range())?, bounds);
    assert_eq!(store.value()?, text);
    assert!(store.redo()?);
    draw(hwnd, &line, &store)?;
    assert_eq!(store.selection(), 4096..4096);
    assert_eq!(store.value()?, text + "X");
    let after = store.owned_caret()?.unwrap();
    let restored = store.span_rects(fox.range())?;
    assert!(!restored.is_empty());
    assert!(store.visible_spans()?.iter().any(|r| r.end == 4096));
    store.invalidate_layout();
    Line::new()?.paint(&store, RECTANGLE, 96)?;
    assert_eq!(store.owned_caret()?, Some(after));
    assert_eq!(store.span_rects(fox.range())?, restored);
    Ok(())
}

fn dense_typing(hwnd: HWND, text: &str, dpi: u32) -> Result<()> {
    typing(hwnd, text, dpi, false)
}

fn typing(hwnd: HWND, text: &str, dpi: u32, submit_first: bool) -> Result<()> {
    let offset = text.encode_utf16().count();
    let mut doc = Document::new(FIELD, 1, text).unwrap();
    doc.select(offset..offset).unwrap();
    let store = Store::multiline(hwnd, doc);
    store.enable_history();
    let binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    let initial = Instant::now();
    assert_eq!(
        line.paint(&store, RECTANGLE, dpi).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    finish(hwnd, &line, &store, RECTANGLE, dpi)?;
    unsafe { GdiFlush().ok()? };
    let initial = initial.elapsed();
    let start = Instant::now();
    for unit in "WX".encode_utf16() {
        binding.character(unit)?;
        assert_eq!(
            line.paint(&store, RECTANGLE, dpi).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        assert!(store.owned_caret()?.is_none());
        if submit_first && unit == u16::from(b'W') {
            // Service the repaint that submits W before delivering X.
            await_paint(hwnd, Instant::now() + Duration::from_secs(10))?;
            assert_eq!(
                line.paint(&store, RECTANGLE, dpi).unwrap_err().code(),
                TS_E_NOLAYOUT
            );
        }
    }
    let dispatch = start.elapsed();
    assert_eq!(store.selection(), offset + 2..offset + 2);
    assert_eq!(finish(hwnd, &line, &store, RECTANGLE, dpi)?, 1);
    unsafe {
        GdiFlush().ok()?;
    }
    println!(
        "{offset} units at {dpi} dpi, submitted={submit_first}, initial {initial:?}, two dispatches {dispatch:?}, through flush {:?}",
        start.elapsed()
    );
    let capture = || -> Result<_> {
        let caret = store.owned_caret()?.unwrap();
        store.clear_caret()?;
        let hit = query(&binding, offset as i32)?;
        Ok((caret, hit, pixels_across(hwnd, RECTANGLE, 406)?))
    };
    let placed = capture()?;
    assert!(
        placed.2.windows(2).any(|pair| pair[0] != pair[1]),
        "blank field"
    );
    assert!(store.undo()?);
    assert_eq!(line.draw(&store, RECTANGLE, dpi, 0)?, 0);
    assert_eq!(store.selection(), offset..offset);
    assert!(store.redo()?);
    assert_eq!(line.draw(&store, RECTANGLE, dpi, 0)?, 0);
    assert!(capture()? == placed);
    let select = |renderer: &Line| -> Result<_> {
        for _ in 0..3 {
            store.navigate(Motion::Left, true)?;
        }
        renderer.paint(&store, RECTANGLE, dpi)?;
        Ok((
            store.selection(),
            store.selection_bounds()?,
            pixels_across(hwnd, RECTANGLE, 406)?,
        ))
    };
    let selected = select(&line)?;
    store.navigate(Motion::End, false)?;
    store.invalidate_layout();
    let fresh = Line::new()?;
    fresh.paint(&store, RECTANGLE, dpi)?;
    assert!(capture()? == placed);
    assert!(select(&fresh)? == selected);
    Ok(())
}

#[test]
#[ignore = "requires a signed-in Windows desktop with TSF"]
fn seeded_edit_and_scroll_across_a_wrapped_word() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    focus(hwnd)?;
    for dpi in [96, 120, 144, 192] {
        for (body, suffix) in [
            ("Latin עברית كتب ", " בית"),
            ("The green fields beyond the river ", " on Monday"),
            ("עברית كتب Latin ", " شمس"),
        ] {
            let text = body.repeat(408) + "draft";
            let mut doc = Document::new(FIELD, 1, &text).unwrap();
            let before = text.encode_utf16().count();
            doc.select(before..before).unwrap();
            let store = Store::multiline(hwnd, doc);
            store.enable_history();
            let binding = Binding::focus(&store)?;
            let line = Line::interactive(hwnd)?;
            draw_at(hwnd, &line, &store, RECTANGLE, dpi)?;
            for unit in suffix.encode_utf16() {
                binding.character(unit)?;
                assert_eq!(draw_at(hwnd, &line, &store, RECTANGLE, dpi)?, 1);
            }
            let end = before + suffix.encode_utf16().count();
            assert_eq!(store.selection(), end..end);
            let examine = |painter: &Line| -> Result<_> {
                let mut shots = Vec::new();
                // Walk each wrap in reverse, then scroll past the last
                // sixteen rows where a replacement layout can begin.
                let mut edges = Vec::new();
                for n in 1..=20 {
                    let (edge, steps) = store.span_lines(end, -n, false)?;
                    assert_eq!(steps, -n);
                    edges.push(edge);
                }
                let caret = store.owned_caret()?.unwrap();
                let last = query(&binding, end as i32 - 1)?;
                assert!(last.2.is_some());
                store.clear_caret()?;
                let first = pixels_across(hwnd, RECTANGLE, 406)?;
                store.select_span(0..end)?;
                store.reveal_span(end..end, false)?;
                painter.paint(&store, RECTANGLE, dpi)?;
                for scroll in [0].into_iter().chain([-2; 10]).chain([2; 10]) {
                    assert_eq!(painter.draw(&store, RECTANGLE, dpi, scroll)?, 0);
                    store.clear_caret()?;
                    let visible = store.visible_spans()?;
                    let range = visible.first().unwrap();
                    let mid = range.start + range.len() / 2;
                    let hit = query(&binding, mid as i32)?;
                    let bounds = geometry::query_span(&binding, 0, end as i32)?;
                    let boxes = store.span_rects(0..end)?;
                    assert!(!boxes.is_empty());
                    assert!(bounds.1);
                    assert_eq!(bounds.0, store.selection_bounds()?);
                    shots.push((
                        visible,
                        hit,
                        bounds,
                        boxes,
                        pixels_across(hwnd, RECTANGLE, 406)?,
                    ));
                }
                assert!(shots[10].0[0].start < edges[15]);
                assert!(
                    shots[0] == shots[20],
                    "scrolling back changed the last rows"
                );
                Ok((edges, caret, last, first, shots))
            };
            let edited = examine(&line)?;
            store.select_span(end..end)?;
            store.reveal_span(end..end, false)?;
            store.invalidate_layout();
            let full = Line::new()?;
            full.paint(&store, RECTANGLE, dpi)?;
            let native = examine(&full)?;
            assert_eq!(edited.0, native.0);
            assert_eq!(edited.1, native.1);
            assert_eq!(edited.2, native.2);
            assert!(edited.3 == native.3);
            for (n, (a, b)) in edited.4.iter().zip(&native.4).enumerate() {
                assert_eq!(a.0, b.0, "{dpi} {n} visible");
                assert_eq!(a.1, b.1, "{dpi} {n} hit");
                assert_eq!(a.2, b.2, "{dpi} {n} bounds");
                assert_eq!(a.3, b.3, "{dpi} {n} boxes");
                assert!(a.4 == b.4, "{dpi} {n} pixels");
            }
        }
    }
    Ok(())
}
