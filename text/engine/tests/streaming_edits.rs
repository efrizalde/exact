use exact_layout::*;
use exact_text::{
    edit::{EditReceipt, ParagraphState, ReflowMetrics},
    lines::{Exclusions, Settings},
};
#[derive(Default)]
struct MeasuredHost {
    calls: usize,
    scalars: usize,
}
impl Shaper for MeasuredHost {
    fn shape(&mut self, r: &ShapeRequest<'_>) -> ShapedRun {
        self.calls += 1;
        self.scalars += r.paragraph[r.target.clone()].chars().count();
        DeterministicShaper { em: 1. }.shape(r)
    }
    fn metrics(&mut self, f: FontId) -> FontMetrics {
        DeterministicShaper { em: 1. }.metrics(f)
    }
    fn fallback(
        &mut self,
        s: &str,
        f: &FontStyle,
        l: Lang,
    ) -> Vec<(std::ops::Range<usize>, FontId)> {
        DeterministicShaper { em: 1. }.fallback(s, f, l)
    }
    fn fallback_is_edit_local(&self) -> bool {
        true
    }
    fn word_boundaries(&mut self, _: &str, _: Lang) -> Option<Segmentation> {
        None
    }
    fn capabilities(&self) -> ShaperCapabilities {
        DeterministicShaper::default().capabilities()
    }
}
fn settings() -> Settings {
    Settings {
        width: LayoutUnit::from_raw(14 * 64),
        ..Default::default()
    }
}
fn stream_law(m: &ReflowMetrics, len: usize) -> bool {
    m.existing_lines_revisited <= 2
        && m.existing_cp_in_windows <= 40
        && m.new_cp_in_windows <= len
        && m.new_lines_emitted <= len
        && m.runs_reshaped <= len + 8
}
fn stream(n: usize) -> (usize, usize) {
    let mut shaper = MeasuredHost::default();
    let mut p = ParagraphState::new(
        String::new(),
        TextStyle::default(),
        settings(),
        Epoch(0),
        &mut shaper,
        None,
    )
    .unwrap();
    let (mut max, mut total) = (0, 0);
    for i in 1..=n {
        let at = p.text().len();
        let token = ["green ", "blue ", "red ", "blue "][i % 4];
        shaper = MeasuredHost::default();
        let m = p
            .apply(
                EditReceipt {
                    range: at..at,
                    new_text: token.into(),
                    epoch: Epoch(i as u64),
                },
                &mut shaper,
                None,
            )
            .unwrap();
        assert!(stream_law(&m, token.len()), "token {i}: {m:?}");
        assert_eq!(m.runs_reshaped, shaper.calls);
        assert!(shaper.scalars <= 40 + token.len());
        max = max.max(m.existing_cp_in_windows);
        total += m.new_cp_in_windows;
    }
    let fresh = ParagraphState::new(
        p.text().to_owned(),
        TextStyle::default(),
        settings(),
        Epoch(n as u64),
        &mut shaper,
        None,
    )
    .unwrap();
    assert_eq!(p.lines(), fresh.lines());
    (max, total)
}
#[test]
fn stream_at_two_sizes() {
    let started = std::time::Instant::now();
    let small = stream(500);
    let small_time = started.elapsed();
    let started = std::time::Instant::now();
    let large = stream(4000);
    println!(
        "elapsed for 500 and 4000 appends: {small_time:?} and {:?}",
        started.elapsed()
    );
    assert_eq!(small.0, large.0);
    println!(
        "500 and 4000 appends: max existing scalars in preparation windows {}, new scalars {} and {}",
        large.0, small.1, large.1
    );
    assert_eq!(large.1, small.1 * 8)
}
#[test]
fn retained_lines_release_their_preparation_windows() {
    let phrase = "Latin עברית كتب ";
    let mut text = phrase.repeat(96);
    let mut host = MeasuredHost::default();
    let options = settings();
    // Every live preparation holds its own copy of the paragraph settings.
    let settings_owner = std::rc::Rc::downgrade(&options.vertical_calc);
    let mut state = ParagraphState::new(
        text.clone(),
        TextStyle::default(),
        options,
        Epoch(0),
        &mut host,
        None,
    )
    .unwrap();
    for i in 1..=8 {
        let at = i * 10 * phrase.len();
        text.replace_range(at..at + 1, "Z");
        let metrics = state
            .apply(
                EditReceipt {
                    range: at..text.len(),
                    new_text: text[at..].into(),
                    epoch: Epoch(i as u64),
                },
                &mut host,
                None,
            )
            .unwrap();
        assert!(metrics.existing_cp_in_windows < text[..at].chars().count());
    }
    let fresh = ParagraphState::new(
        text,
        TextStyle::default(),
        settings(),
        Epoch(8),
        &mut host,
        None,
    )
    .unwrap();
    assert_eq!(state.lines(), fresh.lines());
    assert_eq!(settings_owner.strong_count(), 1);
}
#[test]
fn law_refuses_a_full_preparation_window() {
    let old = "abc ".repeat(500);
    let end = old.len();
    let mut shaper = MeasuredHost::default();
    let mut p = ParagraphState::new(
        old,
        TextStyle::default(),
        settings(),
        Epoch(0),
        &mut shaper,
        None,
    )
    .unwrap();
    // Invalidate the retained geometry to seed a preparation from paragraph start.
    let bands = |_: LayoutUnit, _| vec![(LayoutUnit::ZERO, settings().width)];
    let cost = p
        .apply(
            EditReceipt {
                range: end..end,
                new_text: "abc ".into(),
                epoch: Epoch(1),
            },
            &mut shaper,
            Some(&bands),
        )
        .unwrap();
    assert_eq!(cost.existing_cp_in_windows, end);
    assert!(!stream_law(&cost, 4));
}
fn check(
    input: &str,
    range: std::ops::Range<usize>,
    insert: &str,
    style: TextStyle,
    bands: Option<&Exclusions<'_>>,
) {
    let mut shaper = DeterministicShaper { em: 1. };
    let mut p = ParagraphState::new(
        input.into(),
        style.clone(),
        settings(),
        Epoch(0),
        &mut shaper,
        bands,
    )
    .unwrap();
    p.apply(
        EditReceipt {
            range,
            new_text: insert.into(),
            epoch: Epoch(1),
        },
        &mut shaper,
        bands,
    )
    .unwrap();
    let f = ParagraphState::new(
        p.text().to_owned(),
        style,
        settings(),
        Epoch(1),
        &mut shaper,
        bands,
    )
    .unwrap();
    assert_eq!(p.lines(), f.lines(), "{}", p.text());
}
#[test]
fn adversarial_edits() {
    let normal = TextStyle::default();
    check(
        "words before א . . . א tail text",
        22..22,
        "a",
        normal.clone(),
        None,
    );
    let rtl = "prefix ابت ";
    check(rtl, rtl.len()..rtl.len(), "123", normal.clone(), None);
    let ri = "🇦🇧🇨🇩🇪🇫🇬";
    check(
        ri,
        0..4,
        "",
        TextStyle {
            line_break: LineBreak::Anywhere,
            ..normal.clone()
        },
        None,
    );
    check(
        "----- a א",
        6..7,
        "א",
        TextStyle {
            unicode_bidi: UnicodeBidi::Plaintext,
            ..normal.clone()
        },
        None,
    );
    check("abc e\u{301} def", 5..5, "\u{300}", normal.clone(), None);
    check(
        "one two three four five six seven eight nine",
        14..18,
        "x",
        normal.clone(),
        None,
    );
    let bands = |y: LayoutUnit, _| {
        vec![(
            if y.raw() < 128 {
                LayoutUnit::from_raw(5 * 64)
            } else {
                LayoutUnit::ZERO
            },
            settings().width,
        )]
    };
    check(
        "one two three four five six seven eight nine ten",
        0..0,
        "a much longer first line ",
        normal,
        Some(&bands),
    );
}
#[test]
fn maintains_mapped_prefix_and_suffix_across_edits() {
    let mut s = "red blue green yellow ".repeat(100);
    let mut shaper = DeterministicShaper { em: 1. };
    let mut p = ParagraphState::new(
        s.clone(),
        TextStyle::default(),
        settings(),
        Epoch(0),
        &mut shaper,
        None,
    )
    .unwrap();
    for i in 1..=12 {
        let at = if i % 2 == 0 { s.len() - 25 } else { i * 5 };
        let replacement = if i % 3 == 0 { "  " } else { "orange " };
        s.replace_range(at..at + 1, replacement);
        let m = p
            .apply(
                EditReceipt {
                    range: at..at + 1,
                    new_text: replacement.into(),
                    epoch: Epoch(i as u64),
                },
                &mut shaper,
                None,
            )
            .unwrap();
        let fresh = ParagraphState::new(
            s.clone(),
            TextStyle::default(),
            settings(),
            Epoch(i as u64),
            &mut shaper,
            None,
        )
        .unwrap();
        assert_eq!(p.lines(), fresh.lines());
        if i == 1 {
            assert!(m.existing_cp_in_windows < s.len() / 2)
        }
    }
}

#[test]
#[ignore = "hourly: replays mixed-script replacements and compares all fragments"]
fn mixed_script_replacements_match_every_fragment() {
    let tokens = [
        "ab ", "א ", "ا", "1", "א( ", " ) ", "\u{301}", "🇦", " ", "\n", "\u{2068}", "\u{2069}",
        "界", "z",
    ];
    let mut shaper = DeterministicShaper { em: 1. };
    let style = TextStyle {
        white_space: WhiteSpace::PreWrap,
        overflow_wrap: OverflowWrap::Anywhere,
        ..Default::default()
    };
    let mut text = "abc def ghi jkl mno pqr ".repeat(10);
    let mut state = ParagraphState::new(
        text.clone(),
        style.clone(),
        settings(),
        Epoch(0),
        &mut shaper,
        None,
    )
    .unwrap();
    let mut seed = 29_u32;
    for epoch in 1..=150 {
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed as usize
        };
        let indices: Vec<_> = text
            .char_indices()
            .map(|p| p.0)
            .chain([text.len()])
            .collect();
        let start = next() % indices.len();
        let end = (start + next() % 4).min(indices.len() - 1);
        let bytes = indices[start]..indices[end];
        let insert = tokens[next() % tokens.len()];
        text.replace_range(bytes.clone(), insert);
        state
            .apply(
                EditReceipt {
                    epoch: Epoch(epoch),
                    range: bytes,
                    new_text: insert.into(),
                },
                &mut shaper,
                None,
            )
            .unwrap();
        let fresh = ParagraphState::new(
            text.clone(),
            style.clone(),
            settings(),
            Epoch(epoch),
            &mut shaper,
            None,
        )
        .unwrap();
        assert!(state.lines() == fresh.lines(), "edit {epoch} in {text:?}");
    }
}
#[test]
fn rich_edit_converges_inside_an_open_span() {
    use exact_text::items::{ItemKind, Items};
    let mut shaper = DeterministicShaper { em: 1. };
    let style = TextStyle::default();
    let construct = |text: &str, shaper: &mut dyn Shaper| {
        let mut items = Items::default();
        let node = NodeKey::default();
        let start = ItemKind::InlineBoxStart {
            node,
            direction: Direction::Ltr,
            continuation: false,
            padding_start: LayoutUnit::from_raw(64),
            border_start: LayoutUnit::ZERO,
            margin_start: LayoutUnit::ZERO,
            vertical_align: VerticalAlign::Super,
            paint_only: false,
        };
        items.push(start, 0..0, 0);
        items.push_text(text, 0, 0);
        items.push(
            ItemKind::InlineBoxEnd {
                node,
                padding_end: LayoutUnit::from_raw(64),
                margin_end: LayoutUnit::ZERO,
                border_end: LayoutUnit::ZERO,
            },
            text.len()..text.len(),
            0,
        );
        ParagraphState::with_items(
            text.into(),
            &items,
            vec![style.clone()],
            settings(),
            Epoch(0),
            shaper,
            None,
        )
        .unwrap()
    };
    let mut text = "blue green red yellow ".repeat(30);
    let mut p = construct(&text, &mut shaper);
    text.replace_range(45..48, "abcd");
    let metrics = p
        .apply(
            EditReceipt {
                range: 45..48,
                new_text: "abcd".into(),
                epoch: Epoch(1),
            },
            &mut shaper,
            None,
        )
        .unwrap();
    assert!(metrics.existing_cp_in_windows < text.len() / 2);
    assert_eq!(p.lines(), construct(&text, &mut shaper).lines());
}

#[test]
#[ignore = "hourly: streams across many paragraphs and appends a long word"]
fn streams_into_many_paragraphs_and_appends_a_long_word() {
    for total in [500, 4000] {
        for _ in 0..total / 50 {
            stream(50);
        }
    }
    let mut host = MeasuredHost::default();
    let mut state = ParagraphState::new(
        "blue ".repeat(1000),
        TextStyle {
            word_break: WordBreak::BreakAll,
            ..Default::default()
        },
        settings(),
        Epoch(0),
        &mut host,
        None,
    )
    .unwrap();
    let at = state.text().len();
    let new = "z".repeat(4000);
    host = MeasuredHost::default();
    let m = state
        .apply(
            EditReceipt {
                epoch: Epoch(1),
                range: at..at,
                new_text: new.clone(),
            },
            &mut host,
            None,
        )
        .unwrap();
    assert!(stream_law(&m, new.len()));
    assert!(host.scalars <= new.len() + 40);
    assert!(m.new_lines_emitted > 200)
}

fn plain_paragraph(s: &str) -> ParagraphState {
    ParagraphState::new(
        s.to_owned(),
        TextStyle::default(),
        settings(),
        Epoch(0),
        &mut MeasuredHost::default(),
        None,
    )
    .unwrap()
}

#[test]
fn seeded_repeated_windows_use_edited_source_bytes() {
    // Each word has a multibyte letter and two spaces that collapse to one.
    let word = "café  ";
    let mut text = word.repeat(128);
    let mut state = plain_paragraph(&text);
    let mut retry = false;
    let mut partial = false;
    for (i, (slot, remove, new)) in [(48, 0, word), (81, 1, ""), (52, 1, "mûre  "), (52, 1, word)]
        .into_iter()
        .enumerate()
    {
        let at = slot * word.len();
        let range = at..at + remove * word.len();
        text.replace_range(range.clone(), new);
        let mut windows = Vec::new();
        let mut host = MeasuredHost::default();
        let metrics = state
            .apply_located(
                EditReceipt {
                    range,
                    new_text: new.into(),
                    epoch: Epoch(i as u64 + 1),
                },
                &mut host,
                None,
                None,
                |host, bytes| windows.push((host.calls, bytes)),
            )
            .unwrap();
        assert_eq!(windows[0].0, 0);
        let mut scalars = 0;
        for (_, bytes) in &windows {
            assert!(bytes.start > 0 && bytes.start <= at && bytes.end >= at + new.len());
            scalars += text[bytes.clone()].chars().count();
        }
        for pair in windows.windows(2) {
            assert!(pair[0].0 < pair[1].0);
            assert_eq!(pair[0].1.start, pair[1].1.start);
            assert!(pair[0].1.end < pair[1].1.end);
        }
        assert_eq!(
            scalars,
            metrics.existing_cp_in_windows + metrics.new_cp_in_windows
        );
        retry |= windows.len() > 1;
        partial |= windows.last().unwrap().1.end < text.len();
        assert_eq!(state.lines(), plain_paragraph(&text).lines());
    }
    assert!(retry && partial);
}

#[test]
fn seeded_retry_accounts_for_the_inserted_text() {
    // Three words fit after whitespace collapses. Inserting one or
    // 1,025 shifts the wraps until a full-width word realigns them.
    let word = "café  ";
    for (words, paste, wide_words, attempts) in [
        (512, 1025, 0, 2),
        (200, 1, 0, 2),
        (144, 1, 256, 2),
        // Recover the old wraps in the third or fourth window.
        (200, 1, 490, 3),
        (600, 1, 1400, 4),
        // No recovery. Leave room for a final pass over the tail.
        (512, 1, 0, 3),
        (2900, 1, 0, 4),
        (7600, 1, 0, 5),
    ] {
        let mut text = word.repeat(words);
        text.push_str(&"abcdefghijklmn ".repeat(wide_words));
        let mut state = plain_paragraph(&text);
        let at = 120 * word.len();
        let new_text = word.repeat(paste);
        text.insert_str(at, &new_text);
        let mut host = MeasuredHost::default();
        let mut windows = vec![];
        let cost = state
            .apply_located(
                EditReceipt {
                    range: at..at,
                    new_text,
                    epoch: Epoch(1),
                },
                &mut host,
                None,
                None,
                |_, window| windows.push(window),
            )
            .unwrap();
        assert_eq!(state.lines(), plain_paragraph(&text).lines());
        let tail = text.len() - windows[0].start;
        let total: usize = windows.iter().map(|w| w.len()).sum();
        assert_eq!(windows.len(), attempts, "{windows:?}");
        assert!(total <= 2 * tail, "{windows:?}");
        let full = windows.last().unwrap().end == text.len();
        assert_eq!(full, wide_words == 0, "{windows:?}");
        let partial = attempts - usize::from(full);
        let spent = if full { total - tail } else { total };
        let budget = match partial {
            1 | 2 => tail,
            3 => tail / 2,
            4 => tail / 3,
            _ => unreachable!(),
        };
        assert!(spent <= budget, "{windows:?}");
        assert_eq!(
            cost.new_cp_in_windows,
            windows.len() * paste * word.chars().count()
        );
        assert!(
            host.scalars <= 2 * text.chars().count(),
            "{} scalars shaped",
            host.scalars
        );
    }
}

#[test]
fn seeded_numbered_labels_keep_the_unmoved_rows() {
    let style = TextStyle {
        white_space: WhiteSpace::PreWrap,
        overflow_wrap: OverflowWrap::Anywhere,
        ..Default::default()
    };
    let settings = Settings {
        width: LayoutUnit::from_raw(48 * 64),
        ..Default::default()
    };
    let build = |s: &str| {
        ParagraphState::new(
            s.into(),
            style.clone(),
            settings.clone(),
            Epoch(0),
            &mut MeasuredHost::default(),
            None,
        )
        .unwrap()
    };
    let mut text = "P".repeat(6);
    for i in 0..192 {
        text.push_str(&format!("L{i:04} עברית كتب "));
    }
    let mut state = build(&text);
    let label = text.find("L0096").unwrap();
    for (i, (range, replacement)) in [
        (2..2, "X"),
        (2..3, ""),
        (label..label + 5, "א0096"),
        (label..label + "א0096".len(), "L0096"),
        (label + 5..label + 6, ""),
    ]
    .into_iter()
    .enumerate()
    {
        text.replace_range(range.clone(), replacement);
        let cost = state
            .apply(
                EditReceipt {
                    range,
                    new_text: replacement.into(),
                    epoch: Epoch(i as u64 + 1),
                },
                &mut MeasuredHost::default(),
                None,
            )
            .unwrap();
        assert!(state.lines() == build(&text).lines(), "edit {i}");
        if i < 2 {
            assert!(
                cost.existing_lines_revisited <= 2 && cost.existing_cp_in_windows <= 5 * 48,
                "{cost:?}"
            );
        }
    }
}
