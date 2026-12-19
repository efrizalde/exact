#![cfg(windows)]
use exact_windows_editor::{
    tsf::{Motion, SpanUnit, Store},
    Document, Field,
};
use windows::Win32::{
    Foundation::*,
    System::{LibraryLoader::*, Ole::*},
    UI::{Controls::{RichEdit::*, EM_REPLACESEL}, WindowsAndMessaging::*},
};
use windows_core::{w, ComObject, Owned, Result, PCWSTR};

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

struct Ole;

impl Ole {
    fn enter() -> Result<Self> {
        unsafe { OleInitialize(None)? };
        Ok(Self)
    }
}

impl Drop for Ole {
    fn drop(&mut self) {
        unsafe { OleUninitialize() }
    }
}

#[test]
fn seeded_word_movement_survives_reopening_the_editor() {
    for _ in 0..2 {
        std::thread::spawn(|| -> Result<()> {
            let _ole = Ole::enter()?;
            let store = at("東京です", 0);
            store.navigate(Motion::WordRight, false)?;
            assert_eq!(store.selection(), 2..2);
            let lines = at("東京です\r\n東京です", 0);
            assert_eq!(lines.span_words(0, i32::MAX, false)?, (10, 5));
            assert_eq!(lines.span_words(10, i32::MIN, false)?, (0, -5));
            Ok(())
        })
        .join()
        .unwrap()
        .unwrap();
    }
}

#[path = "../src/tsf/word/japanese.rs"]
mod japanese;

fn rich_edit_moves(text: &str, doc: &Document) -> Result<Vec<(usize, u32, usize)>> {
    let mut moves = Vec::new();
    unsafe {
        let wide: Vec<_> = text.encode_utf16().chain([0]).collect();
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            MSFTEDIT_CLASS,
            PCWSTR::null(),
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
        // On ARM64 a title supplied during creation can lose the first digit.
        SendMessageW(
            edit,
            EM_REPLACESEL,
            None,
            Some(LPARAM(wide.as_ptr() as isize)),
        );
        let mut read = [0u16; 128];
        let count = GetWindowTextW(edit, &mut read);
        for offset in doc.grapheme_starts().chain([doc.units()]) {
            for op in [WB_MOVEWORDPREV, WB_MOVEWORDNEXT] {
                let native = SendMessageW(
                    edit,
                    EM_FINDWORDBREAK,
                    Some(WPARAM(op as usize)),
                    Some(LPARAM(offset as isize)),
                );
                // Rich Edit includes a final paragraph mark beyond the line.
                moves.push((offset, op, (native.0 as usize).min(doc.units())));
            }
        }
        DestroyWindow(edit)?;
        assert_eq!(String::from_utf16(&read[..count as usize]).unwrap(), text);
    }
    Ok(moves)
}

// Some Windows installations have no Chinese or Japanese word dictionary.
// In that case check the control's single-character moves and the editor's
// ICU words independently. Each bar marks a word boundary in the fixture.
#[test]
fn seeded_word_steps_match_rich_edit_at_grapheme_stops() -> Result<()> {
    let _ole = Ole::enter()?;
    let _module = unsafe {
        Owned::new(LoadLibraryExW(
            w!("msftedit.dll"),
            None,
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )?)
    };
    let text = "今日は東京です".encode_utf16().collect::<Vec<_>>();
    let segmenter = japanese::segmenter("und")?;
    assert!(japanese::spans(&segmenter, &text)?.is_empty());
    let block = "A\n今日は東京です\r\nB";
    let chars = block.chars();
    assert_eq!(japanese::prefix(chars.clone(), Some(&segmenter), 5), 5);
    assert_eq!(japanese::prefix(chars.clone(), None, 500), 4);
    assert_eq!(japanese::prefix(chars.clone().rev(), None, 500), 3);
    assert_eq!(
        japanese::prefix(chars.clone(), Some(&segmenter), 500),
        chars.count()
    );
    assert_eq!(
        japanese::prefix("あ".repeat(4097).chars(), Some(&segmenter), 4097),
        4096
    );
    let neutral = |language: &str| -> Result<bool> {
        Ok(matches!(
            japanese::segmenter(language)?,
            japanese::Rules::Neutral
        ))
    };
    let chinese = neutral("zh-CN")?;
    let japanese = neutral("ja-JP")?;
    let mut compared = 0;
    let mut different = 0;
    for (sample, fallback) in [
        ("  one   two ", false),
        ("hello\tworld", false),
        ("a\t\tb", false),
        ("a!\t b", false),
        ("a \t\tb\t", false),
        ("🦊\tA\tB", false),
        ("a\u{a0}b\u{3000}c", false),
        ("a \u{2009} b", false),
        ("3\u{202f}500\u{2009}kg", false),
        ("one\u{200b}\u{2009}two", false),
        ("A\u{1680}B\u{205f}C", false),
        ("a\u{2009}!\u{2009}b", false),
        ("a\u{2009}🦊\u{2009}b", false),
        ("a\u{2003}b\u{2007}c", false),
        ("a\t\u{2009}\tb", false),
        ("https://example.org/a?lang=en", false),
        ("C:\\notes\\read-me.txt", false),
        ("isn’t red", false),
        ("١٢٣٫٤٥ ١٬٢٣٤ ١،٢", false),
        ("１２３，４５６", false),
        ("Ａ＿Ｂ ３．１４ １；２", false),
        ("left·right", false),
        ("!，a，!b", false),
        ("a!—b…!c", false),
        ("a—🦊b", false),
        ("x©®!y", false),
        ("A・!B!・C", false),
        ("a。!b!。c", false),
        ("don't stop", false),
        ("ab_cd 3.14", false),
        ("hello, world!", false),
        ("a... b", false),
        ("e\u{301}cole", false),
        ("a👩‍💻! x", false),
        ("🦊🦊", false),
        ("中文|输入|法", chinese),
        ("ภาษาไทย", false),
        ("東京|です", japanese),
        ("今日|は|東京|です", japanese),
        ("本日|は|東京|です", japanese),
        ("こんにちは|世界", japanese),
        ("お|元気|です|か", japanese),
        ("明日|は|行く", japanese),
        ("国際|空港|に|到着", japanese),
    ] {
        let text = sample.replace('|', "");
        let doc = document(&text);
        let mut stops = vec![0];
        for word in sample.split('|') {
            stops.push(stops.last().unwrap() + word.encode_utf16().count());
        }
        for (offset, op, native) in rich_edit_moves(&text, &doc)? {
            let right = op == WB_MOVEWORDNEXT;
            let store = at(&text, offset);
            let key = if right {
                Motion::WordRight
            } else {
                Motion::WordLeft
            };
            store.navigate(key, false)?;
            let target = if fallback {
                assert_eq!(
                    native,
                    doc.adjacent(offset, right).unwrap(),
                    "{text:?} at {offset}, action {op}"
                );
                if right {
                    stops
                        .iter()
                        .copied()
                        .find(|&n| n > offset)
                        .unwrap_or(doc.units())
                } else {
                    stops.iter().copied().rfind(|&n| n < offset).unwrap_or(0)
                }
            } else {
                native
            };
            assert_eq!(
                store.selection(),
                target..target,
                "{text:?} at {offset}, action {op}"
            );
            compared += 1;
            different += usize::from(target != native);
        }
    }
    assert_eq!(compared, 766);
    println!(
        "Compared {compared} word moves against Rich Edit, {different} dictionary differences"
    );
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
fn seeded_word_deletion_keeps_the_adjacent_cell() -> Result<()> {
    for separator in ["\t", "\u{2009}\u{202f}"] {
        let text = format!("hello{separator}world");
        let end = 5 + separator.encode_utf16().count();
        for (caret, forward) in [(end, false), (5, true)] {
            let store = at(&text, caret);
            store.enable_history();
            store.delete_word(forward)?;
            assert_eq!(store.value()?, "helloworld");
            assert_eq!(store.take_edits()[0].replaced, 5..end);
            assert!(store.undo()?);
            assert_eq!(store.value()?, text);
            assert_eq!(store.selection(), caret..caret);
            let motion = if forward {
                Motion::WordRight
            } else {
                Motion::WordLeft
            };
            store.navigate(motion, true)?;
            assert_eq!(store.selected_text()?, separator);
        }
    }
    let store = at("🦊\t\tred", 4);
    assert_eq!(store.span_words(2, 2, false)?, (4, 2));
    store.delete_words(false, 2)?;
    assert_eq!(store.value()?, "🦊red");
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
fn seeded_paragraph_steps_match_the_keyboard() -> Result<()> {
    let text = "🦊\r\n\nab\r\n";
    let store = at(text, 0);
    assert!(store.span_paragraphs(1, 1, false).is_err());
    for (point, count, dest, moved) in [
        (0, i32::MAX, 9, 3),
        (9, i32::MIN, 0, -3),
        (3, 2, 5, 2),
        (3, -1, 0, -1),
        (4, 1, 5, 1),
        (5, -1, 4, -1),
        (6, -2, 4, -2),
        (8, 6, 9, 1),
        (9, 1, 9, 0),
        (0, -1, 0, 0),
    ] {
        assert_eq!(store.span_paragraphs(point, count, false)?, (dest, moved));
        assert_eq!(store.span_lines(point, count, false)?, (dest, moved));
        store.select_span(point..point)?;
        let motion = if count > 0 {
            Motion::ParagraphDown
        } else {
            Motion::ParagraphUp
        };
        let presses = count.unsigned_abs().min(u16::MAX as u32) as u16;
        store.advance(motion, true, presses)?;
        assert_eq!(store.selection(), point.min(dest)..point.max(dest));
        assert_eq!(store.caret_offset(), dest);
    }
    // A nonempty range needs text at its destination.
    assert_eq!(store.span_paragraphs(0, i32::MAX, true)?, (5, 2));
    assert_eq!(store.span_paragraphs(5, 1, true)?, (5, 0));
    assert_eq!(store.span_paragraphs(6, 0, false)?, (6, 0));
    let last = at(&(text.to_owned() + "界"), 0);
    assert_eq!(last.span_paragraphs(0, i32::MAX, true)?, (9, 3));
    assert_eq!(last.span_paragraphs(0, i32::MAX, false)?, (10, 4));
    assert_eq!(at("", 0).span_paragraphs(0, i32::MAX, true)?, (0, 0));
    Ok(())
}

#[test]
fn seeded_document_move_keeps_a_nonempty_range_at_the_end() -> Result<()> {
    let store = at("ab\n🦊", 0);
    let jump = |at, count, expand| store.span_move(at, SpanUnit::Document, count, expand);
    assert_eq!(jump(0, i32::MAX, true)?, (0, 0));
    assert_eq!(jump(0, i32::MAX, false)?, (5, 1));
    assert_eq!(jump(2, 0, false)?, (2, 0));
    assert_eq!(jump(5, 1, false)?, (5, 0));
    assert_eq!(jump(5, i32::MIN, false)?, (0, -1));
    assert!(jump(4, 1, false).is_err());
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
fn seeded_word_ranges_count_only_reachable_destinations() -> Result<()> {
    let text = "a b\r\n\r\ne\u{301} 🦊\n";
    let store = Store::multiline(HWND::default(), document(text));
    let offsets: [usize; 8] = [0, 2, 3, 5, 7, 10, 12, 13];
    for (i, &at) in offsets.iter().enumerate() {
        for count in [i32::MIN, -3, -1, 0, 1, 4, i32::MAX] {
            for expand in [false, true] {
                let last = offsets.len() - 1 - usize::from(expand);
                if i <= last {
                    let j = i.saturating_add_signed(count as isize).min(last);
                    assert_eq!(
                        store.span_words(at, count, expand)?,
                        (offsets[j], j as i32 - i as i32)
                    );
                }
            }
        }
    }
    assert!(store.span_words(11, 2, false).is_err());
    assert_eq!(store.span_words(8, -2, false)?, (5, -2));

    let line = at("one two", 0);
    assert_eq!(line.span_words(1, i32::MAX, true)?, (4, 1));
    assert_eq!(line.span_words(5, i32::MAX, true)?, (5, 0));
    assert_eq!(line.span_words(1, i32::MAX, false)?, (7, 2));
    Ok(())
}

#[test]
fn seeded_word_search_agrees_with_the_whole_line() -> Result<()> {
    let sample = "A don't\tred_3.14\u{2009}kg 🦊🦊 👩‍🚒 e\u{301}cole! עברית كتب ภาษาไทย ";
    let width = sample.encode_utf16().count();
    let short = at(&sample.repeat(3), 0);
    let long = at(&sample.repeat(256), 0);
    let shift = width * 127;
    for p in document(&sample.repeat(3))
        .grapheme_starts()
        .filter(|at| (width..2 * width).contains(at))
    {
        for forward in [false, true] {
            assert_eq!(
                long.span_step(p + shift, SpanUnit::Word, forward)?,
                short.span_step(p, SpanUnit::Word, forward)? + shift
            );
        }
    }

    let text = format!("oak {} ash", "!".repeat(8192));
    let store = at(&text, 6000);
    store.navigate(Motion::WordLeft, false)?;
    assert_eq!(store.selection(), 4..4);
    store.navigate(Motion::WordRight, true)?;
    assert_eq!(store.selected_text()?, "!".repeat(8192) + " ");
    Ok(())
}

#[test]
fn seeded_word_stops_survive_mixed_rope_chunks() -> Result<()> {
    let _ole = Ole::enter()?;
    let phrase = "今日は東京です ";
    let short = at(phrase, 0);
    let width = phrase.encode_utf16().count();
    for (prefix, first) in [("ab_3.14\t", "ab"), ("🦊\u{2009}🦊\t", "🦊")] {
        let mut line = prefix.repeat(2048);
        let start = line.encode_utf16().count();
        line.push_str(phrase);
        line.push_str(&prefix.repeat(2048));
        let store = at(&line, start + width);
        assert_eq!(store.span_words(0, 1, false)?, (2, 1));
        assert_eq!(store.span_words(2, 1, false)?, (3, 1));
        assert_eq!(store.span_words(3, -1, false)?, (2, -1));
        for i in 0..width {
            for (offset, count) in [(i, 1), (i + 1, -1)] {
                let (to, moved) = short.span_words(offset, count, false)?;
                assert_eq!(
                    store.span_words(start + offset, count, false)?,
                    (start + to, moved)
                );
            }
        }
        store.navigate(Motion::WordRight, true)?;
        assert_eq!(store.selected_text()?, first);
    }
    Ok(())
}

#[test]
fn seeded_word_moves_cross_a_partial_line_of_stops() -> Result<()> {
    let text = "🦊\r\n".to_owned() + &"red a x ".repeat(32768) + "\r\nend";
    let offset = |word: usize| 4 + word / 3 * 8 + [0, 4, 6][word % 3];
    let middle = 3 * 16384;
    let store = at(&text, offset(middle));
    store.navigate(Motion::WordRight, false)?;
    store.advance(Motion::WordRight, true, 4096)?;
    assert_eq!(store.selection(), offset(middle + 1)..offset(middle + 4097));

    let store = at(&text, offset(middle));
    store.navigate(Motion::WordRight, false)?;
    store.navigate(Motion::WordLeft, false)?;
    for (key, n, stop) in [
        (Motion::WordLeft, (middle - 2) as u16, 2),
        (Motion::WordRight, u16::MAX, 65537),
    ] {
        store.advance(key, false, n)?;
        assert_eq!(store.selection(), offset(stop)..offset(stop));
    }
    store.delete_words(true, 32769)?;
    assert_eq!(
        store.take_edits()[0].replaced,
        offset(65537)..offset(98304) + 5
    );
    Ok(())
}

#[test]
fn seeded_word_counts_cross_whole_lines_like_individual_steps() -> Result<()> {
    let _ole = Ole::enter()?;
    let rows = "  don't!\t\t3.14\u{202f}kg\r\n\r\n\n  !..x\r♟\u{2028}🦊\n👩‍🚒...🦊\n\u{301}e\u{301}cole\r\nעברית كتب ภาษาไทย\n";
    let text = format!(
        "{}東京です\r\n{}\n{}\n",
        rows.repeat(90),
        "a".repeat(4500),
        rows.repeat(90)
    );
    compare_counts(&text)?;
    compare_counts(&kana_note().repeat(4))
}

fn compare_counts(text: &str) -> Result<()> {
    let single = at(text, 0);
    let mut stops = vec![0];
    let end = text.encode_utf16().count();
    while *stops.last().unwrap() != end {
        let point = *stops.last().unwrap();
        let next = single.span_step(point, SpanUnit::Word, true)?;
        assert!(next > point);
        stops.push(next);
    }
    for first in [0, 1, stops.len() / 2, stops.len() - 2, stops.len() - 1] {
        let store = at(text, stops[first]);
        for n in [i32::MIN, -1601, -257, 257, 1601, i32::MAX] {
            for expand in [false, true] {
                let last = stops.len() - 1 - usize::from(expand);
                if first <= last {
                    let to = first.saturating_add_signed(n as isize).min(last);
                    assert_eq!(
                        store.span_words(stops[first], n, expand)?,
                        (stops[to], to as i32 - first as i32)
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn seeded_dictionary_retries_after_a_failed_line() -> Result<()> {
    let mut active = None;
    let missing = || Err(windows_core::Error::from(E_FAIL));
    let read = |id: &u32| Ok(*id);
    assert!(japanese::lookup(&mut active, missing, read).is_err());
    assert_eq!(japanese::lookup(&mut active, || Ok(1), read)?, 1);
    assert_eq!(japanese::lookup(&mut active, missing, read)?, 1);
    assert!(japanese::lookup(&mut active, missing, |_| missing()).is_err());
    assert_eq!(japanese::lookup(&mut active, || Ok(2), read)?, 2);
    Ok(())
}

#[test]
fn seeded_dictionary_rejects_an_edit_during_lookup_or_release() -> Result<()> {
    use windows::Win32::UI::TextServices::TS_E_SYNCHRONOUS;
    let store = at("東京です", 0);
    let current = || store.edit_target();
    let moved = japanese::checked(current, || store.navigate(Motion::Right, false));
    assert_eq!(moved.unwrap_err().code(), TS_E_SYNCHRONOUS);
    assert_eq!(store.selection(), 1..1);

    struct Release<'a>(&'a Store);
    impl Drop for Release<'_> {
        fn drop(&mut self) {
            self.0.insert("A").unwrap();
            self.0.select_span(1..1).unwrap();
        }
    }
    let changed = japanese::release(Some(Release(&store)), current);
    assert_eq!(changed.unwrap_err().code(), TS_E_SYNCHRONOUS);
    assert_eq!(store.selection(), 1..1);
    assert_eq!(store.span_text(1..2, -1)?, [u16::from(b'A')]);
    Ok(())
}

fn kana_note() -> String {
    "今日は東京です\r\nお元気ですか\n\n👩‍🚒 東京は雨ですか\r\n名前 a.3 は入力\n国際空港に到着\n"
        .repeat(24)
}

#[test]
fn seeded_japanese_walk_matches_separate_keys_in_both_directions() -> Result<()> {
    let _ole = Ole::enter()?;
    let text = kana_note();
    let end = text.encode_utf16().count();
    for (from, sign, edge) in [(0, 1, end), (end, -1, 0)] {
        let reference = at(&text, from);
        let mut stops = vec![from];
        let mut p = from;
        while p != edge {
            let next = reference.span_step(p, SpanUnit::Word, sign > 0)?;
            assert_ne!(next, p);
            stops.push(next);
            p = next;
        }
        let store = at(&text, from);
        for (n, &target) in stops.iter().enumerate().step_by(37) {
            let count = sign * n as i32;
            assert_eq!(store.span_words(from, count, false)?, (target, count));
        }
        store.enable_history();
        let steps = stops.len() / 2;
        store.delete_words(sign > 0, steps as u16)?;
        let target = stops[steps];
        assert_eq!(
            store.take_edits()[0].replaced,
            from.min(target)..from.max(target)
        );
        assert!(store.undo()?);
        assert_eq!(
            store.span_text(0..end, -1)?,
            text.encode_utf16().collect::<Vec<_>>()
        );
    }
    Ok(())
}

#[test]
#[ignore = "measure Japanese word movement on Windows with optimizations"]
fn japanese_word_movement_cost() -> Result<()> {
    let _ole = Ole::enter()?;
    let text = kana_note();
    let (_, steps) = at(&text, 0).span_words(0, i32::MAX, false)?;
    measure_word_moves(&text, steps)
}

#[test]
#[ignore = "measure a long word request on Windows with optimizations"]
fn multiline_word_movement_cost() -> Result<()> {
    measure_word_moves(&"Latin עברית كتب \r\n".repeat(4096), 16384)
}

fn measure_word_moves(text: &str, steps: i32) -> Result<()> {
    use std::time::Instant;
    let end = text.encode_utf16().count();
    for (from, count, to) in [(0, steps, end), (end, -steps, 0)] {
        let mut batch = Vec::new();
        let mut single = Vec::new();
        for trial in 0..9 {
            let store = at(text, from);
            let start = Instant::now();
            let result = store.span_words(from, count, false)?;
            let elapsed = start.elapsed();
            assert_eq!(result, (to, count));
            let store = at(text, from);
            let mut point = from;
            let start = Instant::now();
            for _ in 0..count.unsigned_abs() {
                point = store.span_step(point, SpanUnit::Word, count > 0)?;
            }
            let individual = start.elapsed();
            assert_eq!(point, to);
            if trial > 0 {
                batch.push(elapsed);
                single.push(individual);
            }
        }
        batch.sort_unstable();
        single.sort_unstable();
        println!(
            "{count} word steps, one request {:?}, individual {:?}",
            batch[3], single[3]
        );
        assert!(batch[3] < single[3] / 2);
    }
    Ok(())
}

#[test]
#[ignore = "measure word movement on Windows with optimizations"]
fn repeated_word_movement_cost() -> Result<()> {
    use std::time::Instant;
    let _ole = Ole::enter()?;
    let mut repeated = false;
    for (sample, copies) in [
        ("Latin עברית كتب ", 4096),
        ("本日は東京です ", 512),
        ("red a x ", 32768),
    ] {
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
    assert!(!repeated, "repeated the whole line walk");
    Ok(())
}
