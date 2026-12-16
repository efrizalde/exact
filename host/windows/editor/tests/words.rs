#![cfg(windows)]
use exact_windows_editor::{
    tsf::{Motion, Store},
    Document, Field,
};
use windows::Win32::{
    Foundation::*,
    System::{LibraryLoader::*, Ole::*},
    UI::{Controls::RichEdit::*, WindowsAndMessaging::*},
};
use windows_core::{w, ComObject, Result, PCWSTR};

fn document(text: &str) -> Document {
    Document::new(
        Field {
            session: 1,
            generation: 1,
            node: 1,
        },
        1,
        text,
    )
    .unwrap()
}

fn at(text: &str, offset: usize) -> ComObject<Store> {
    let mut doc = document(text);
    doc.select(offset..offset).unwrap();
    Store::new(HWND::default(), doc)
}

#[test]
fn seeded_one_grapheme_is_not_one_word() -> Result<()> {
    let store = at("e\u{301}cole  🦊  東京", 0);
    store.navigate(Motion::WordRight, true)?;
    assert_eq!(store.selection(), 0..8);
    store.navigate(Motion::WordRight, true)?;
    assert_eq!(store.selection(), 0..12);
    store.navigate(Motion::WordLeft, true)?;
    assert_eq!(store.selection(), 0..8);
    Ok(())
}

#[test]
fn seeded_word_steps_match_rich_edit_at_grapheme_stops() -> Result<()> {
    unsafe {
        OleInitialize(None)?;
        let module = LoadLibraryExW(w!("msftedit.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let mut compared = 0;
        for text in [
            "  one   two ",
            "don't stop",
            "ab_cd 3.14",
            "hello, world!",
            "a... b",
            "e\u{301}cole",
            "a👩‍💻! x",
            "🦊🦊",
            "中文输入法",
            "ภาษาไทย",
            "東京です",
            "今日は東京です",
            "本日は東京です",
            "こんにちは世界",
            "お元気ですか",
            "明日は行く",
            "国際空港に到着",
        ] {
            let wide: Vec<_> = text.encode_utf16().chain([0]).collect();
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                MSFTEDIT_CLASS,
                PCWSTR(wide.as_ptr()),
                WINDOW_STYLE::default(),
                0,
                0,
                400,
                80,
                None,
                None,
                None,
                None,
            )?;
            let mut read = [0u16; 128];
            let count = GetWindowTextW(edit, &mut read);
            assert_eq!(String::from_utf16(&read[..count as usize]).unwrap(), text);
            let doc = document(text);
            for offset in doc.grapheme_starts().chain([doc.units()]) {
                for (key, op) in [
                    (Motion::WordLeft, WB_MOVEWORDPREV),
                    (Motion::WordRight, WB_MOVEWORDNEXT),
                ] {
                    let native = SendMessageW(
                        edit,
                        EM_FINDWORDBREAK,
                        Some(WPARAM(op as usize)),
                        Some(LPARAM(offset as isize)),
                    );
                    // Rich Edit includes a final paragraph mark beyond the line.
                    let target = (native.0 as usize).min(doc.units());
                    let store = at(text, offset);
                    store.navigate(key, false)?;
                    assert_eq!(
                        store.selection(),
                        target..target,
                        "{text:?} at {offset}, action {op}"
                    );
                    compared += 1;
                }
            }
            DestroyWindow(edit)?;
        }
        FreeLibrary(module)?;
        OleUninitialize();
        println!("Compared {compared} word moves against Rich Edit");
    }
    Ok(())
}

#[test]
fn seeded_repeated_movement_preserves_the_active_end() -> Result<()> {
    let text = "Latin אבג\r\n\r\n界 orange 🦊\nlast";
    for point in [0, 2, 11, text.encode_utf16().count()] {
        for motion in [
            Motion::WordLeft,
            Motion::WordRight,
            Motion::ParagraphUp,
            Motion::ParagraphDown,
        ] {
            let reference = at(text, point);
            for count in 1..=12 {
                reference.navigate(motion, true)?;
                let grouped = at(text, point);
                assert_eq!(grouped.advance(motion, true, count)?, 0);
                assert!(grouped.edit_target() == reference.edit_target());
            }
        }
    }
    Ok(())
}

#[test]
fn seeded_held_word_delete_matches_selecting_words_across_lines() -> Result<()> {
    let text = "Latin אבג\r\n\r\n界 orange 🦊\nlast";
    for (point, forward, motion) in [
        (0, true, Motion::WordRight),
        (text.encode_utf16().count(), false, Motion::WordLeft),
    ] {
        let reference = at(text, point);
        for count in 1..=12 {
            reference.navigate(motion, true)?;
            let store = at(text, point);
            store.delete_words(forward, count)?;
            let edits = store.take_edits();
            assert_eq!(edits.len(), 1);
            assert_eq!(edits[0].replaced, reference.selection());
        }
    }
    Ok(())
}

#[test]
fn seeded_word_deletion_stays_on_the_active_line() -> Result<()> {
    let padding = "z".repeat(61) + "\r\n";
    for lines in [2048, 16384] {
        let mut text = padding.repeat(lines / 2);
        let base = text.len();
        text.push_str("x  e\u{301}cole 🦊\r\n");
        text.push_str(&padding.repeat(lines / 2));
        let store = at(&text, base + 3);
        store.delete_word(true)?;
        let changes = store.take_edits();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].replaced, base + 3..base + 10);
        assert!(changes[0].inserted.is_empty());
        store.delete_word(false)?;
        assert_eq!(store.take_edits()[0].replaced, base..base + 3);
        store.navigate(Motion::WordLeft, false)?;
        assert_eq!(store.selection(), base - 2..base - 2);
        store.navigate(Motion::WordRight, false)?;
        assert_eq!(store.selection(), base..base);
        store.navigate(Motion::WordRight, true)?;
        store.delete_word(false)?;
        assert_eq!(store.take_edits()[0].replaced, base..base + 2);
    }
    Ok(())
}

#[test]
fn seeded_paragraph_stops_ignore_wraps_and_preserve_hard_breaks() -> Result<()> {
    let middle = "🦊".repeat(32768);
    let text = format!("ab\r\n\r\n{middle}\nx");
    let end = text.encode_utf16().count();
    let store = at(&text, end);
    for start in [end - 1, 6, 4, 0, 0] {
        store.navigate(Motion::ParagraphUp, true)?;
        assert_eq!(store.selection(), start..end);
    }
    for start in [4, 6, end - 1, end, end] {
        store.navigate(Motion::ParagraphDown, true)?;
        assert_eq!(store.selection(), start..end);
    }
    let store = at(&text, 200);
    store.navigate(Motion::ParagraphUp, false)?;
    assert_eq!(store.selection(), 6..6);
    store.navigate(Motion::ParagraphDown, true)?;
    assert_eq!(store.selected_text()?, middle + "\n");
    Ok(())
}

#[test]
fn seeded_word_stops_track_same_length_edits_and_undo() -> Result<()> {
    let store = at("one abc", 7);
    store.enable_history();
    store.navigate(Motion::WordLeft, false)?;
    assert_eq!(store.selection(), 4..4);
    store.navigate(Motion::SelectAll, false)?;
    store.insert("a beach")?;
    store.navigate(Motion::WordLeft, false)?;
    assert_eq!(store.selection(), 2..2);
    assert!(store.undo()?);
    store.navigate(Motion::End, false)?;
    store.navigate(Motion::WordLeft, false)?;
    assert_eq!(store.selection(), 4..4);
    assert!(store.redo()?);
    store.navigate(Motion::End, false)?;
    store.delete_word(false)?;
    assert_eq!(store.take_edits().last().unwrap().replaced, 2..7);
    Ok(())
}

#[test]
#[ignore = "measure word movement on Windows with optimizations"]
fn repeated_word_movement_cost() -> Result<()> {
    use std::time::Instant;
    unsafe { OleInitialize(None)? };
    let mut repeated = false;
    for (sample, copies) in [("Latin עברית كتب ", 4096), ("本日は東京です ", 512)] {
        let text = sample.repeat(copies) + "oak ash";
        let end = text.encode_utf16().count();
        let mut first = Vec::new();
        let mut warm = Vec::new();
        for trial in 0..11 {
            let store = at(&text, end);
            let run = || -> Result<_> {
                let start = Instant::now();
                store.navigate(Motion::WordLeft, false)?;
                let elapsed = start.elapsed();
                assert_eq!(store.selection(), end - 3..end - 3);
                store.navigate(Motion::End, false)?;
                Ok(elapsed)
            };
            let cold = run()?;
            if trial > 0 {
                first.push(cold);
                for _ in 0..10 {
                    warm.push(run()?);
                }
            }
        }
        first.sort_unstable();
        warm.sort_unstable();
        println!(
            "{end} units, first Ctrl+Left median {:?}, repeated p95 {:?}",
            first[4], warm[94]
        );
        repeated |= warm[94] >= first[4] / 4;
    }
    unsafe { OleUninitialize() };
    assert!(!repeated, "repeated the whole line walk");
    Ok(())
}
