use exact_windows_editor::{Document, Field, Refused};

const FIELD: Field = Field {
    session: 7,
    generation: 2,
    node: 19,
};

#[test]
fn seeded_held_key_uses_whole_characters_that_fit_the_replacement() {
    let mut doc = Document::new(FIELD, 1, "ab").unwrap().with_limit(6);
    let mut bytes = [0; 4];
    doc.select(1..2).unwrap();
    let text = doc.typed_text('🦊', u16::MAX, &mut bytes);
    assert_eq!(text, "🦊🦊");
    doc.replace(doc.selection(), &text).unwrap();
    let text = doc.typed_text('界', 3, &mut bytes);
    assert_eq!(text, "界");
    doc.replace(doc.selection(), &text).unwrap();
    doc.select(0..1).unwrap();
    let text = doc.typed_text('🦊', 2, &mut bytes);
    assert!(matches!(
        doc.replace(doc.selection(), &text),
        Err(Refused::TooLong)
    ));
    assert_eq!(doc.selection(), 0..1);
    doc.select(1..5).unwrap();
    assert_eq!(doc.typed_text('🦊', 3, &mut bytes), "🦊🦊");
}

#[test]
fn seeded_half_surrogate_never_becomes_a_caret() {
    let mut doc = Document::new(FIELD, 10, "a🦊b").unwrap();
    assert!(matches!(doc.replace(2..3, "!"), Err(Refused::Position)));
    assert_eq!(doc.revision(), 0);
    let mut out = [0; 3];
    assert_eq!(doc.read(2..4, &mut out).unwrap(), 2);
    assert_eq!(out, [0xdd8a, b'b' as u16, 0]);
    let edit = doc.replace(1..3, "東京").unwrap().unwrap();
    assert_eq!((edit.field, edit.displayed, edit.revision), (FIELD, 10, 1));
    assert_eq!(doc.selection(), 3..3);
    assert_eq!(doc.read(1..4, &mut out), Ok(3));
    assert_eq!(String::from_utf16(&out).unwrap(), "東京b");
}

#[test]
fn seeded_delayed_engine_write_cannot_rewind_an_edit() {
    let mut doc = Document::new(FIELD, 11, "").unwrap();
    doc.replace(0..0, "a").unwrap();
    doc.replace(1..1, "b").unwrap();
    assert!(!doc.reconcile(FIELD, 12, 1, "a"));
    assert!(!doc.reconcile(
        Field {
            generation: 1,
            ..FIELD
        },
        13,
        2,
        "old"
    ));
    assert!(!doc.reconcile(FIELD, 10, 2, "old"));
    let mut out = [0; 2];
    assert_eq!(doc.read(0..2, &mut out), Ok(2));
    assert_eq!(String::from_utf16(&out).unwrap(), "ab");
    assert!(doc.reconcile(FIELD, 14, 2, "AB"));
    assert_eq!(doc.read(0..2, &mut out), Ok(2));
    assert_eq!(String::from_utf16(&out).unwrap(), "AB");
}

#[test]
fn seeded_whole_document_publication_exceeds_a_local_edit() {
    for lines in [2048, 16384] {
        let text = format!("{}\n", "a".repeat(63)).repeat(lines);
        let mut doc = Document::new(FIELD, 1, &text).unwrap();
        let at = text.len() / 2;
        let edit = doc.replace(at..at + 1, "x").unwrap().unwrap();
        let within_bound =
            |range: std::ops::Range<usize>, inserted: &str| range.len() <= 1 && inserted.len() <= 1;
        assert!(within_bound(edit.replaced, &edit.inserted));
        assert!(!within_bound(0..text.len(), &text));
        assert!(matches!(doc.replace(at..at + 1, "x"), Ok(None)));
    }
}

#[test]
fn seeded_adjacent_replacements_keep_the_composition_anchored() {
    let mut doc = Document::new(FIELD, 1, "🦊東京X").unwrap();
    doc.mark(Some(2..4)).unwrap();
    doc.replace(0..2, "A").unwrap();
    assert_eq!(doc.composition(), Some(1..3));
    doc.replace(3..4, "🎨").unwrap();
    assert_eq!(doc.composition(), Some(1..3));

    // Input at either edge can extend the current reading.
    doc.replace(1..1, "旧").unwrap();
    doc.replace(4..4, "駅").unwrap();
    assert_eq!(doc.composition(), Some(1..5));
    doc.replace(1..5, "").unwrap();
    assert_eq!(doc.composition(), Some(1..1));
    doc.replace(1..1, "新宿").unwrap();
    assert_eq!(doc.composition(), Some(1..3));
}

#[test]
fn seeded_composition_projects_only_whole_scalars_inside_the_windows_range() {
    let mut doc = Document::new(FIELD, 1, "東京").unwrap();
    doc.mark(Some(1..2)).unwrap();
    doc.replace(0..2, "🎨駅").unwrap();
    assert_eq!(doc.composition(), Some(2..3));
    doc.replace(0..3, "西京").unwrap();
    assert_eq!(doc.composition(), Some(1..2));

    doc.mark(Some(0..1)).unwrap();
    doc.replace(0..2, "🎨").unwrap();
    assert_eq!(doc.composition(), Some(0..0));
    doc.replace(0..2, "京都").unwrap();
    assert_eq!(doc.composition(), Some(0..1));
    doc.mark(Some(1..1)).unwrap();
    doc.replace(0..2, "🎨").unwrap();
    assert_eq!(doc.composition(), Some(2..2));
    assert!(doc.mark(Some(1..2)).is_err());
}

#[test]
fn seeded_composition_cannot_be_truncated_or_overwritten() {
    let mut doc = Document::new(FIELD, 1, "a").unwrap().with_limit(2);
    assert!(matches!(doc.replace(1..1, "🦊"), Err(Refused::TooLong)));
    doc.mark(Some(1..1)).unwrap();
    assert!(doc.replace(1..1, "きょう").unwrap().unwrap().composing);
    assert_eq!(doc.composition(), Some(1..4));
    assert!(!doc.reconcile(FIELD, 2, 1, "overwritten"));
    assert!(doc.replace(1..4, "京").unwrap().unwrap().composing);
    assert_eq!(doc.composition(), Some(1..2));
    doc.mark(None).unwrap();
    assert!(doc.reconcile(FIELD, 3, 2, "a京"));
    assert_eq!(doc.selection(), 2..2);
    assert_eq!(doc.revision(), 2);
}

#[test]
fn seeded_navigation_never_splits_graphemes_or_a_newline() {
    let mut doc = Document::new(FIELD, 1, "a\u{301}👩‍🚀\r\n東").unwrap();
    let positions = [0, 2, 7, 9, 10];
    for pair in positions.windows(2) {
        assert_eq!(doc.adjacent(pair[0], true), Ok(pair[1]));
        assert_eq!(doc.adjacent(pair[1], false), Ok(pair[0]));
    }
    doc.select(2..7).unwrap();
    assert_eq!(
        doc.replace(doc.selection(), "").unwrap().unwrap().replaced,
        2..7
    );
    assert_eq!(doc.adjacent(2, true), Ok(4));
    assert_eq!(doc.adjacent(0, false), Ok(0));
}

#[test]
fn seeded_repeated_deletion_counts_the_selection_once() {
    let text = "a\u{301}👩🏽‍🚀\r\n🇯🇵🇺🇦z";
    let mut doc = Document::new(FIELD, 1, text).unwrap();
    let edges = [0, 2, 9, 11, 15, 19, 20];
    let last = edges.len() - 1;
    for i in 0..=last {
        for j in i..=last {
            doc.select(edges[i]..edges[j]).unwrap();
            for count in [0u16, 1, 2, 3, 5, u16::MAX] {
                let more = usize::from(count.max(1)) - usize::from(i != j);
                assert_eq!(
                    doc.repeated_deletion(false, count),
                    Ok(edges[i.saturating_sub(more)]..edges[j])
                );
                assert_eq!(
                    doc.repeated_deletion(true, count),
                    Ok(edges[i]..edges[last.min(j + more)])
                );
                assert_eq!(doc.selection(), edges[i]..edges[j]);
            }
        }
    }

    let flags = "🇯🇵".repeat(32768);
    let mut doc = Document::new(FIELD, 1, &flags).unwrap();
    let end = doc.units();
    doc.select(end..end).unwrap();
    assert_eq!(doc.repeated_deletion(false, 32767), Ok(4..end));
    assert_eq!(doc.repeated_deletion(false, u16::MAX), Ok(0..end));
}

#[test]
fn seeded_deletion_after_an_interior_service_caret_keeps_neighbors() {
    for cluster in ["a\u{301}", "👩🏽‍🚀", "🇯🇵", "क्‍ष", "\r\n"] {
        let text = format!("x{cluster}y");
        let mut doc = Document::new(FIELD, 1, &text).unwrap();
        let end = 1 + cluster.encode_utf16().count();
        for (i, _) in cluster.char_indices().skip(1) {
            let inside = 1 + cluster[..i].encode_utf16().count();
            doc.select(inside..inside).unwrap();
            assert_eq!(doc.host_selection(true), end..end);
            assert_eq!(doc.host_selection(false), 1..1);
            for forward in [false, true] {
                assert_eq!(doc.deletion(forward), Ok(1..end), "{text:?} at {inside}");
                assert_eq!(doc.selection(), inside..inside);
            }
        }
        doc.select(1..1).unwrap();
        assert_eq!(doc.deletion(false), Ok(0..1));
        doc.select(end..end).unwrap();
        assert_eq!(doc.deletion(true), Ok(end..end + 1));
    }
}

#[test]
fn seeded_host_target_preserves_a_service_selection_and_composition() {
    let mut doc = Document::new(FIELD, 1, "a\u{301}b").unwrap().with_limit(3);
    doc.select(0..1).unwrap();
    assert_eq!(doc.host_selection(true), 0..1);
    assert_eq!(doc.deletion(true), Ok(0..1));
    doc.select(1..1).unwrap();
    doc.mark(Some(0..2)).unwrap();
    assert_eq!(doc.host_selection(true), 1..1);
    assert_eq!(doc.host_selection(false), 1..1);
    doc.mark(None).unwrap();
    let insert = doc.host_selection(true);
    assert_eq!(insert, 2..2);
    assert!(matches!(doc.replace(insert, "x"), Err(Refused::TooLong)));
    assert_eq!(doc.selection(), 1..1);
}

#[test]
fn seeded_short_walk_agrees_with_the_entire_paragraph() {
    let mut text = "東京".repeat(510);
    let prefix = text.chars().count();
    let start = text.encode_utf16().count();
    text.push_str(concat!(
        "\u{600}a\u{301}👩🏽‍🚀👨‍👧‍👦🇬🇧🇯🇵🇫",
        "क्\u{200d}ष كتب עברית 한글 각\r\n",
        "न\u{94d}\u{93c}द 🏳️‍🌈\n東🦊"
    ));
    let mut doc = Document::new(FIELD, 1, &text).unwrap();
    let stops: Vec<_> = doc.grapheme_starts().chain([doc.units()]).collect();
    let mut at = start;
    for ch in text.chars().skip(prefix).chain(['\0']) {
        let prev = stops[stops.partition_point(|&p| p < at) - 1];
        let next = stops.partition_point(|&p| p <= at);
        doc.select(at..at).unwrap();
        let aligned = stops[stops.partition_point(|&p| p < at)];
        let leading = if aligned == at { at } else { prev };
        assert_eq!(doc.host_selection(false), leading..leading);
        doc.align_caret();
        assert_eq!(doc.selection(), aligned..aligned, "caret at {at}");
        assert_eq!(doc.adjacent(at, false), Ok(prev), "back at {at}");
        assert_eq!(
            doc.adjacent(at, true),
            Ok(stops.get(next).copied().unwrap_or(doc.units())),
            "forward at {at}"
        );
        if ch.len_utf16() == 2 {
            assert_eq!(doc.adjacent(at + 1, false), Err(Refused::Position));
        }
        at += ch.len_utf16();
    }
}

#[test]
#[ignore = "measure a pair of adjacent stops in a release build"]
fn long_paragraph_navigation_cost() {
    for word in ["Latin עברית كتب ", "京都から東京まで"] {
        for n in [2048, 65536, 1 << 20] {
            let text = word.repeat(n / word.encode_utf16().count());
            let doc = Document::new(FIELD, 1, &text).unwrap();
            let mut times = Vec::with_capacity(100);
            for i in 0..110 {
                let at = doc.units() - 1 - i;
                let start = std::time::Instant::now();
                let prev = doc.adjacent(at, false).unwrap();
                let next = doc.adjacent(at, true).unwrap();
                let elapsed = start.elapsed();
                assert_eq!((prev, next), (at - 1, at + 1));
                if i >= 10 {
                    times.push(elapsed);
                }
            }
            times.sort_unstable();
            println!(
                "{word} {n} units, two stops, n=100 p50={:?} p95={:?}",
                times[49], times[94]
            );
        }
    }
}

#[test]
#[ignore = "measure the isolated store in a release build"]
fn single_character_replacement_cost() {
    for lines in [2048, 16384] {
        let text = format!("{}\n", "a".repeat(63)).repeat(lines);
        let mut doc = Document::new(FIELD, 1, &text).unwrap();
        let mut timings = Vec::with_capacity(200);
        for n in 0..220 {
            let at = 64 * ((n * 997) % lines) + 2;
            let start = std::time::Instant::now();
            let edit = doc.replace(at..at + 1, "x").unwrap().unwrap();
            let elapsed = start.elapsed();
            assert_eq!(edit.replaced, at..at + 1);
            if n >= 20 {
                timings.push(elapsed);
            }
        }
        timings.sort_unstable();
        println!(
            "{lines} lines, store only, n=200 p50={:?} p95={:?}",
            timings[99], timings[189]
        );
    }
}

#[test]
fn seeded_overlong_commit_restores_selected_text_and_keeps_adjacent_lines() {
    for lines in [2048, 16384] {
        let side = format!("{}\n", "a".repeat(63)).repeat(lines / 2);
        let text = format!("{side}🦊{side}");
        let at = side.len();
        let mut doc = Document::new(FIELD, 1, &text)
            .unwrap()
            .with_limit(lines * 64 + 2);
        doc.select(at..at + 2).unwrap();
        doc.mark(Some(doc.selection())).unwrap();
        doc.replace(at..at + 2, "きょう").unwrap();
        doc.mark(Some(at + 1..at + 3)).unwrap();
        doc.replace(at + 1..at + 3, "ょうと").unwrap();
        assert_eq!(doc.units(), lines * 64 + 4);
        let undo = doc.mark(None).unwrap();
        assert_eq!(doc.units(), lines * 64 + 2, "overlong commit survived");
        assert_eq!(doc.selection(), at..at + 2);
        assert_eq!(doc.composition(), None);
        let mut out = [0; 4];
        assert_eq!(doc.read(at - 1..at + 3, &mut out), Ok(4));
        assert_eq!(String::from_utf16(&out).unwrap(), "\n🦊a");
        let undo = undo.unwrap();
        assert_eq!(undo.replaced, at..at + 4);
        assert_eq!(undo.inserted, "🦊");
        assert!(!undo.composing);
        assert_eq!(undo.revision, 3);
        assert!(!doc.reconcile(FIELD, 2, 2, "stale"));
    }
}

#[test]
fn seeded_late_limit_preserves_mark_until_commit_and_restores_selection() {
    let mut doc = Document::new(FIELD, 1, "a🦊").unwrap();
    doc.select(1..3).unwrap();
    doc.mark(Some(1..3)).unwrap();
    assert!(doc.replace(1..3, "とうきょう").unwrap().unwrap().composing);
    doc.set_limit(2);
    assert_eq!(doc.composition(), Some(1..6));
    let undo = doc.mark(None).unwrap().unwrap();
    assert_eq!(undo.replaced, 1..6);
    assert_eq!(undo.inserted, "🦊");
    assert_eq!(doc.selection(), 1..3);
    assert!(matches!(doc.replace(3..3, "!"), Err(Refused::TooLong)));
    doc.replace(1..3, "京").unwrap();
    assert_eq!(doc.units(), 2);
}

#[path = "../src/tsf/wheel.rs"]
mod wheel;

#[test]
fn seeded_wheel_runs_match_each_clipped_turn() {
    // Include pages shorter than one step and a last page that starts
    // between rows. Compare every possible start in these small documents.
    for code in 0..4_usize.pow(6) {
        let turns: [i32; 6] = std::array::from_fn(|i| [-2, -1, 1, 2][(code >> (2 * i)) & 3]);
        let mut pending = wheel::Wheel::default();
        assert!(pending.is_empty());
        for turn in turns {
            assert!(!pending.full());
            pending.push(turn);
        }
        for (pitch, page, end) in [(1, 3, 8), (3, 2, 7), (2, 3, 5)] {
            let move_by =
                |at: i32, lines: i32| (at + (lines * pitch).clamp(-page, page)).clamp(0, end);
            for start in 0..=end {
                assert_eq!(
                    pending.steps().fold(start, move_by),
                    turns.into_iter().fold(start, move_by),
                    "turns {turns:?} from {start} at pitch {pitch}, page {page}"
                );
            }
        }
    }
}

#[test]
fn seeded_wheel_runs_bound_replay_even_at_extreme_distances() {
    for step in [i32::MIN, i32::MAX, 1] {
        let mut pending = wheel::Wheel::default();
        for _ in 0..505 {
            assert!(!pending.full());
            pending.push(step);
        }
        assert!(pending.full());
        assert!(pending.steps().eq(std::iter::repeat_n(step, 505)));
    }
}
