use exact_layout::*;
use exact_text::{
    items::Items,
    linebreak::{tailored, CssLineBreakConfig},
    lines::{Prepared, Settings},
    whitespace,
};
use std::collections::BTreeSet;
fn px(n: f64) -> LayoutUnit {
    LayoutUnit::from_f64(n, Rounding::NearestAway).unwrap()
}
fn prepare(text: &str, style: TextStyle, width: f64) -> Prepared {
    Prepared::new(
        &Items::plain(text),
        &[style],
        Settings {
            width: px(width),
            ..Default::default()
        },
        &mut DeterministicShaper { em: 1. },
    )
    .unwrap()
}
fn simple(text: &str, mode: WhiteSpace, width: f64) -> Vec<exact_text::lines::Line> {
    let p = prepare(
        text,
        TextStyle {
            white_space: mode,
            ..Default::default()
        },
        width,
    );
    p.layout(&mut DeterministicShaper { em: 1. }, None)
}
#[test]
fn space_modes_and_source_map() {
    let input = "a  b\nc";
    assert_eq!(simple(input, WhiteSpace::Pre, 2.).len(), 2);
    let wrap = simple(input, WhiteSpace::PreWrap, 2.);
    assert_eq!(wrap.len(), 3);
    assert_eq!(wrap[0].used, px(1.));
    assert_eq!(wrap[0].glyphs.len(), 3);
    let broken = simple("a   b", WhiteSpace::BreakSpaces, 2.);
    assert_eq!(broken[0].source, 0..2);
    let f = whitespace::phase_one(
        &Items::plain("a  \t\n  b"),
        &[TextStyle {
            white_space: WhiteSpace::PreLine,
            ..Default::default()
        }],
    );
    assert_eq!(f.text, "a\nb");
    assert_eq!(f.source(1), 4..5);
    let f = whitespace::phase_one(&Items::plain("界 \r\n 語  😀"), &[TextStyle::default()]);
    assert_eq!(f.text, "界 語 😀");
    assert_eq!(f.source(1), 3..7);
    assert_eq!(f.source(3).len(), 2);
    let mut items = Items::plain("a😀");
    assert_eq!(items.utf16_offset(5), Some(3));
    assert_eq!(items.utf16_offset(3), None);
    items.push_text("z", 5, 0);
    assert_eq!(items.utf16_offset(6), Some(4));
}
#[test]
fn browser_corpus() {
    let corpus = include_str!("breaks.txt");
    let key = corpus
        .lines()
        .find_map(|s| s.strip_prefix("# engine "))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    let starts = format!("= {key}");
    let dict = format!("= {key}-words");
    let mut input = "";
    let mut expected = BTreeSet::new();
    let mut errors = vec![];
    let mut checked = 0;
    let mut dir = Direction::Ltr;
    for row in corpus.lines() {
        if let Some(header) = row.strip_prefix("@ ") {
            dir = if header.split_whitespace().nth(2) == Some("rtl") {
                Direction::Rtl
            } else {
                Direction::Ltr
            };
            continue;
        }
        if row.starts_with('#') || row.is_empty() {
            continue;
        }
        if !row.starts_with("= ") {
            input = row;
            continue;
        }
        let mut fields = row[2..].split_whitespace();
        let entry = fields.next().unwrap();
        if entry == &starts[2..] {
            expected = fields.map(|s| s.parse::<usize>().unwrap()).collect();
            continue;
        }
        if entry != &dict[2..] {
            continue;
        }
        let words: Vec<_> = fields.map(|s| s.parse().unwrap()).collect();
        let items = Items::plain(input);
        let styles = [TextStyle::default()];
        let flow = whitespace::phase_one(&items, &styles);
        let mut host = support::RecordedWords(
            words
                .into_iter()
                .map(|b: usize| {
                    flow.byte(
                        (0..flow.cells.len())
                            .collect::<Vec<_>>()
                            .partition_point(|&i| flow.source(i).start < b),
                    )
                })
                .collect(),
        );
        let p = Prepared::new(
            &items,
            &styles,
            Settings {
                width: px(0.),
                direction: dir,
                ..Default::default()
            },
            &mut host,
        )
        .unwrap();
        let actual: BTreeSet<_> = p
            .layout(&mut host, None)
            .iter()
            .filter_map(|l| {
                input[l.source.clone()]
                    .char_indices()
                    .find(|&(_, c)| !matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c'))
                    .map(|(i, _)| l.source.start + i)
            })
            .skip(1)
            .collect();
        for &b in expected.symmetric_difference(&actual) {
            errors.push((checked, b, expected.contains(&b)))
        }
        checked += 1;
    }
    assert_eq!(checked, 271);
    assert_eq!(
        errors,
        [
            (196, 45, false),
            (196, 827, false),
            (210, 33, false),
            (211, 793, false),
            (215, 769, false)
        ],
        "dictionary-provider differences recorded with the corpus"
    );
    println!("{checked} captured paragraphs");
}

mod support;
use exact_text::{
    items::ItemKind,
    shaping::{self, Joining},
};
use support::Contextual;
#[test]
fn contextual_glyphs_and_span_edges() {
    let mut shaper = Contextual::default();
    let style = TextStyle::default();
    for pad in [0, 1] {
        let mut items = Items::plain("f");
        let node = NodeKey::default();
        items.push(
            ItemKind::InlineBoxStart {
                node,
                direction: Direction::Ltr,
                continuation: false,
                padding_start: px(f64::from(pad)),
                border_start: LayoutUnit::ZERO,
                margin_start: LayoutUnit::ZERO,
                vertical_align: VerticalAlign::Baseline,
                paint_only: pad == 0,
            },
            1..1,
            0,
        );
        items.push_text("i", 1, 0);
        items.push(
            ItemKind::InlineBoxEnd {
                node,
                padding_end: LayoutUnit::ZERO,
                border_end: LayoutUnit::ZERO,
                margin_end: LayoutUnit::ZERO,
            },
            2..2,
            0,
        );
        let p = Prepared::new(
            &items,
            std::slice::from_ref(&style),
            Settings::default(),
            &mut shaper,
        )
        .unwrap();
        let lines = p.layout(&mut shaper, None);
        if pad == 0 {
            assert_eq!(lines[0].glyphs.len(), 1);
            assert_eq!(lines[0].glyphs[0].source, 0..2);
            assert_eq!(lines[0].glyphs[0].glyph.id, 0xfb01)
        } else {
            assert_eq!(lines[0].glyphs.len(), 2);
            assert_eq!(lines[0].used, px(3.))
        }
    }
    let p = Prepared::new(
        &Items::plain("xa"),
        &[style],
        Settings::default(),
        &mut shaper,
    )
    .unwrap();
    let cached = &p.runs[0];
    let a = cached
        .on_line(
            &mut shaper,
            "xa",
            &p.styles[0],
            0..1,
            Joining::WholeRun,
            Default::default(),
        )
        .unwrap();
    let mut b = a.clone();
    b.glyphs[0] = cached.glyphs[0].clone();
    assert_eq!(a.glyphs[0].advance, b.glyphs[0].advance);
    assert!(!shaping::runs_glyph_equal(&a, &b));
    for change in 0..3 {
        let mut b = a.clone();
        match change {
            0 => b.glyphs[0].x_offset = 0.5,
            1 => b.glyphs[0].y_offset = 1.,
            _ => b.glyphs[0].cluster += 1,
        };
        assert!(!shaping::runs_glyph_equal(&a, &b))
    }
}
#[test]
fn soft_hyphen_is_a_shaped_source_cluster() {
    let mut s = Contextual::default();
    let p = Prepared::new(
        &Items::plain("ab\u{ad}cd"),
        &[TextStyle::default()],
        Settings {
            width: px(3.),
            ..Default::default()
        },
        &mut s,
    )
    .unwrap();
    let l = p.layout(&mut s, None);
    assert_eq!(l.len(), 2);
    let hyphen = l[0].glyphs.last().unwrap();
    assert_eq!(hyphen.glyph.id, '‐' as u32);
    assert_eq!(hyphen.source, 2..4);
    let p = Prepared::new(
        &Items::plain("ab\u{ad}cd"),
        &[TextStyle::default()],
        Settings::default(),
        &mut s,
    )
    .unwrap();
    assert_eq!(p.layout(&mut s, None)[0].glyphs.len(), 4);
}
#[test]
fn tabs_indent_and_bands() {
    let style = TextStyle {
        white_space: WhiteSpace::Pre,
        ..Default::default()
    };
    let mut s = DeterministicShaper { em: 1. };
    let p = Prepared::new(
        &Items::plain("a\tb\nc\td"),
        &[style],
        Settings {
            width: px(20.),
            indent: px(2.),
            tab_size: 4.,
            ..Default::default()
        },
        &mut s,
    )
    .unwrap();
    let l = p.layout(&mut s, None);
    assert_eq!(l[0].glyphs[1].inline, px(4.));
    assert_eq!(l[1].glyphs[1].inline, px(4.));
    let l = p.layout(&mut s, Some(&|_, _| vec![(px(1.), px(20.))]));
    assert_eq!(l[0].glyphs[1].inline, px(8.));

    let mut settings = p.settings.clone();
    settings.direction = Direction::Rtl;
    let rtl = Prepared::new(&Items::plain("a\tb\nc\td"), &p.styles, settings, &mut s).unwrap();
    for (left, right, advance) in [(1., 20., 1.), (0., 19., 4.)] {
        let lines = rtl.layout(&mut s, Some(&|_, _| vec![(px(left), px(right))]));
        let tab = lines[0]
            .text_ranges
            .iter()
            .find(|item| item.range.character == '\t')
            .unwrap();
        assert_eq!(tab.range.width, px(advance));
    }
}
#[test]
fn emergency_joining_and_cluster_assignment() {
    let mut s = Contextual::default();
    let style = TextStyle {
        word_break: WordBreak::BreakAll,
        ..Default::default()
    };
    for mode in [Joining::WholeRun, Joining::VirtualJoiner] {
        let p = Prepared::new(
            &Items::plain("بببب"),
            std::slice::from_ref(&style),
            Settings {
                width: px(2.),
                joining: mode,
                ..Default::default()
            },
            &mut s,
        )
        .unwrap();
        let l = p.layout(&mut s, None);
        assert_eq!(l.len(), 2);
        for glyph in l.iter().flat_map(|l| &l.glyphs) {
            let reference = p.runs[0]
                .glyphs
                .iter()
                .find(|g| g.cluster == glyph.glyph.cluster)
                .unwrap();
            assert_eq!(&glyph.glyph, reference)
        }
    }
    let p = Prepared::new(
        &Items::plain("بلاب"),
        &[style],
        Settings {
            width: px(2.),
            ..Default::default()
        },
        &mut s,
    )
    .unwrap();
    let l = p.layout(&mut s, None);
    assert!(l.iter().all(|l| l.bytes.end != 4));
}
#[test]
fn logarithmic_refit_and_budgeted_walk() {
    let mut s = Contextual::default();
    let p = Prepared::new(
        &Items::plain(&"z".repeat(512)),
        &[TextStyle {
            word_break: WordBreak::BreakAll,
            ..Default::default()
        }],
        Settings {
            width: px(200.),
            ..Default::default()
        },
        &mut s,
    )
    .unwrap();
    s.calls = 0;
    let mut job = p.job();
    let std::task::Poll::Ready(Some(l)) = job.next(&p, &mut s, None, &mut Budget::new(999)) else {
        panic!()
    };
    assert_eq!(l.bytes.end, 100);
    assert!(s.calls <= 11, "{}", s.calls);
}
#[test]
fn intrinsic_emergency_and_rounding() {
    for (mode, min) in [(OverflowWrap::Anywhere, 1.), (OverflowWrap::BreakWord, 4.)] {
        let p = prepare(
            "abcd ef",
            TextStyle {
                overflow_wrap: mode,
                ..Default::default()
            },
            2.,
        );
        assert_eq!(
            p.min_content_width(&mut DeterministicShaper { em: 1. }),
            px(min)
        );
        assert_eq!(
            p.max_content_width(&mut DeterministicShaper { em: 1. }),
            px(7.)
        );
        assert_eq!(
            p.layout(&mut DeterministicShaper { em: 1. }, None)[0]
                .bytes
                .end,
            2
        );
    }
    for (words, width) in [("XXX XXXX", 1843), ("XXXX XXX", 1844)] {
        let mut shaper = DeterministicShaper { em: 12.0 * 0.6 };
        let prepared = Prepared::new(
            &Items::plain(words),
            &[TextStyle::default()],
            Settings::default(),
            &mut shaper,
        )
        .unwrap();
        assert_eq!(prepared.min_content_width(&mut shaper).raw(), width);
    }
    for (width, expected) in [(1.004, 64), (1.006, 64), (1.015625, 64), (1.016, 66)] {
        let mut s = DeterministicShaper { em: width };
        let p = Prepared::new(
            &Items::plain("a"),
            &[TextStyle::default()],
            Settings {
                width: px(1.),
                ..Default::default()
            },
            &mut s,
        )
        .unwrap();
        assert_eq!(p.layout(&mut s, None)[0].used.raw(), expected);
    }
}

#[test]
fn every_css_mode_respects_graphemes_and_dictionary_offsets() {
    use exact_text::grapheme;
    let s = "ก้ข 👩‍💻🇦🇧";
    let egc = grapheme::boundaries(s);
    let words: Vec<_> = s.char_indices().map(|p| p.0).collect();
    for line_break in [
        LineBreak::Auto,
        LineBreak::Loose,
        LineBreak::Normal,
        LineBreak::Strict,
        LineBreak::Anywhere,
    ] {
        for word_break in [
            WordBreak::Normal,
            WordBreak::BreakAll,
            WordBreak::KeepAll,
            WordBreak::BreakWord,
        ] {
            let b = tailored(
                s,
                CssLineBreakConfig {
                    line_break,
                    word_break,
                    overflow_wrap: OverflowWrap::Anywhere,
                    ..Default::default()
                },
                &words,
            );
            assert!(b.iter().all(|b| egc.contains(&b.byte)));
        }
    }
    let small = "あぁ";
    let breaks = |mode| {
        tailored(
            small,
            CssLineBreakConfig {
                line_break: mode,
                ..Default::default()
            },
            &[],
        )
        .len()
    };
    assert_eq!(breaks(LineBreak::Loose), 2);
    assert_eq!(breaks(LineBreak::Strict), 1);
    assert_eq!(breaks(LineBreak::Normal), 1);
}

#[test]
fn lb20a_word_initial_hyphen_and_lb25_currency_match_chrome() {
    let mut failures = Vec::new();
    let mut check_marked = |marked: &str| {
        let text: String = marked.chars().filter(|c| !matches!(c, '|' | '/')).collect();
        let found: Vec<usize> = tailored(&text, CssLineBreakConfig::default(), &[])
            .into_iter()
            .map(|b| b.byte)
            .collect();
        let mut at = 0;
        for ch in marked.chars() {
            match ch {
                '|' => {
                    if !found.contains(&at) {
                        failures.push(format!("no break at {at} in {marked:?}: {found:?}"));
                    }
                }
                '/' => {
                    if found.contains(&at) {
                        failures.push(format!("break at {at} in {marked:?}: {found:?}"));
                    }
                }
                _ => at += ch.len_utf8(),
            }
        }
    };
    // Unicode 16.0/18.0 UAX #14 LB20a: word-initial HY and HH (e.g. U+2010)
    // stay with the following letter at start of text or after SP, ZW, CB, GL,
    // or mandatory break, plus tab under CSS tailoring. U+2013 (en dash) is
    // class BA in Unicode 17.0/18.0 (only HH in Unicode 16.0).
    for marked in [
        "-/Привет",
        "‐/word",
        "x |‐/word",
        "x |-/שלום",
        "x |-/é",
        "x |‐/α",
        "x\t|‐/α",
        "x\n|‐/α",
        "x\u{200b}|‐/α",
        "x\u{a0}‐/α",
        "по-|русски",
        "a‐|α",
        "x |‐|中",
        "x |‐1",
        "（税込）|￥/1,000",
        "Price)|€/5",
        "「本」|％",
        "€|(a)",
        "¥|（a）",
        "（100）/％",
        "€/(5)",
        "1,/％",
        "1:/€",
    ] {
        check_marked(marked);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[test]
fn script_extensions_brackets_and_metric_identity() {
    use exact_text_tables::Script as UcdScript;
    let s = "a(あー)z";
    let p = prepare(s, TextStyle::default(), 100.);
    let script = |c| {
        p.runs
            .iter()
            .find(|r| r.run.bytes.contains(&s.find(c).unwrap()))
            .unwrap()
            .run
            .script
    };
    assert_eq!(script('ー'), UcdScript::Hiragana);
    assert_eq!(script(')'), UcdScript::Latin);
    let p = prepare("a .", TextStyle::default(), 100.);
    assert_eq!(p.itemization.committed_through, 1);
    let mut items = Items::plain("f");
    items.push_text("i", 1, 1);
    let styles = [
        TextStyle::default(),
        TextStyle {
            lang: Lang(2),
            ..Default::default()
        },
    ];
    let mut host = Contextual::default();
    let p = Prepared::new(&items, &styles, Settings::default(), &mut host).unwrap();
    assert_eq!(p.runs.len(), 2);
}
#[test]
fn atomic_baseline_half_leading_and_tall_exclusion_band() {
    let mut items = Items::plain("a");
    items.push(
        ItemKind::AtomicInline {
            node: NodeKey::default(),
            width: px(2.),
            height: px(5.),
            baseline: px(3.),
            vertical_align: VerticalAlign::Baseline,
            out_of_flow: false,
        },
        1..4,
        0,
    );
    let mut s = DeterministicShaper { em: 1. };
    let style = TextStyle {
        line_height: Some(px(2.)),
        ..Default::default()
    };
    let p = Prepared::new(
        &items,
        &[style],
        Settings {
            width: px(8.),
            ..Default::default()
        },
        &mut s,
    )
    .unwrap();
    let l = p.layout(
        &mut s,
        Some(&|top, bottom| {
            if top == LayoutUnit::ZERO && bottom > px(2.) {
                vec![(px(2.), px(8.))]
            } else {
                vec![(LayoutUnit::ZERO, px(8.))]
            }
        }),
    );
    assert_eq!(l[0].height, px(5.));
    assert_eq!(l[0].baseline, px(3.));
    assert_eq!(l[0].origin, px(2.));
    assert_eq!(l[0].atomics[0].inline, px(3.));
    assert_eq!(l[0].atomics[0].source, 1..4);
}
/// Text, a zero-size atomic inline, then more text, in lines of `width`
/// one-unit advances. `out_of_flow` marks the atomic as an out-of-flow
/// box's place; without it the atomic is content with a fragment.
fn around_an_atomic(
    before: &str,
    after: &str,
    out_of_flow: bool,
    mode: WhiteSpace,
    direction: Direction,
    width: f64,
) -> Vec<exact_text::lines::Line> {
    let mut items = Items::plain(before);
    let at = before.len();
    items.push(
        ItemKind::AtomicInline {
            node: NodeKey::default(),
            width: LayoutUnit::ZERO,
            height: LayoutUnit::ZERO,
            baseline: LayoutUnit::ZERO,
            vertical_align: VerticalAlign::Baseline,
            out_of_flow,
        },
        at..at + 1,
        0,
    );
    items.push_text(after, at + 1, 0);
    let mut shaper = DeterministicShaper { em: 1. };
    let style = TextStyle {
        white_space: mode,
        ..Default::default()
    };
    let settings = Settings {
        width: px(width),
        direction,
        ..Default::default()
    };
    Prepared::new(&items, &[style], settings, &mut shaper)
        .unwrap()
        .layout(&mut shaper, None)
}
/// An out-of-flow box's place is no content of its line (CSS Text 3 §4.1.3
/// and §5.1, UAX #9 L1). Each leg has its seed: the same atomic with a
/// fragment keeps the space, wraps at the atomic, and ends the line's
/// trailing white space.
#[test]
fn an_out_of_flow_place_is_no_content_of_its_line() {
    use Direction::{Ltr, Rtl};
    use WhiteSpace::{Normal, PreWrap};
    let at = |line: &exact_text::lines::Line| line.atomics[0].inline;
    // A collapsible space that fits before the place trails: the line is
    // its text, and the place follows the text.
    let lines = around_an_atomic("aaa ", "bb", true, Normal, Ltr, 5.);
    assert_eq!(
        (lines.len(), lines[0].used, at(&lines[0])),
        (2, px(3.), px(3.))
    );
    let seeded = around_an_atomic("aaa ", "bb", false, Normal, Ltr, 5.);
    assert_eq!((seeded[0].used, at(&seeded[0])), (px(4.), px(4.)));
    // A space that does not fit ends the line, and the place starts the next.
    let lines = around_an_atomic("aaa ", "bb", true, Normal, Ltr, 3.);
    assert_eq!((lines[0].used, lines[0].atomics.len()), (px(3.), 0));
    assert_eq!(at(&lines[1]), LayoutUnit::ZERO);
    // A space before a place in the middle of a line stays.
    let lines = around_an_atomic("a ", "b", true, Normal, Ltr, 5.);
    assert_eq!(
        (lines.len(), lines[0].used, at(&lines[0])),
        (1, px(3.), px(2.))
    );
    // A preserved space is kept and hangs as it does without the place.
    let lines = around_an_atomic("aaa ", "bb", true, PreWrap, Ltr, 5.);
    assert_eq!(lines[0].hanging, Some([px(3.), px(4.)]));
    assert_eq!(at(&lines[0]), px(4.));
    // The place introduces no wrap opportunity: the word around it is whole.
    let lines = around_an_atomic("aa aaa", "bb", true, Normal, Ltr, 6.);
    assert_eq!(
        (lines.len(), lines[0].used, lines[1].used),
        (2, px(2.), px(5.))
    );
    assert_eq!(at(&lines[1]), px(3.));
    let seeded = around_an_atomic("aa aaa", "bb", false, Normal, Ltr, 6.);
    assert_eq!((seeded[0].used, seeded[1].used), (px(6.), px(2.)));
    // In a right-to-left line a preserved space before the place is the
    // line's trailing white space: it and the place lie at the line's end.
    let lines = around_an_atomic("aaa ", "bb", true, PreWrap, Rtl, 5.);
    assert_eq!(at(&lines[0]), px(1.));
    let seeded = around_an_atomic("aaa ", "bb", false, PreWrap, Rtl, 5.);
    assert_eq!(at(&seeded[0]), px(5.));
    // A removed space leaves the place after the text it follows.
    let lines = around_an_atomic("aaa ", "bb", true, Normal, Rtl, 5.);
    assert_eq!((lines[0].used, at(&lines[0])), (px(3.), px(5.)));
}
#[test]
fn checkpoints_resume_weak_types_and_lookahead() {
    use exact_text::{bidi, linebreak};
    use exact_text_tables::BidiClass;
    let s = "ا12";
    let p = bidi::resolve(s, Some(0));
    let cp = &p.checkpoints[0];
    assert_eq!(cp.strong, BidiClass::AL);
    let rest = bidi::resume(&s[cp.byte..], cp);
    assert_eq!(rest.classes, p.classes[1..]);
    assert_eq!(rest.levels, p.levels[1..]);
    let p = bidi::resolve("(ا", Some(0));
    assert!(p.checkpoints.is_empty());
    assert!(bidi::resolve("ا", None).checkpoints.is_empty());
    let s = "a (12.3)  🇦🇧🇨🇩 ก";
    let all = linebreak::opportunities(s, Default::default());
    for (i, cp) in all.iter().enumerate().take(all.len() - 1) {
        let resumed = linebreak::opportunities(&s[cp.byte..], cp.state);
        assert_eq!(resumed.len(), all.len() - i);
        for (actual, old) in resumed.iter().zip(&all[i..]) {
            assert_eq!(actual.byte + cp.byte, old.byte);
            assert_eq!(actual.after_lookahead, old.after_lookahead)
        }
    }
    let mut items = Items::default();
    items.push_bidi_edge(UnicodeBidi::BidiOverride, Direction::Rtl, true, 0, 0);
    items.push_text("ab", 0, 0);
    items.push_bidi_edge(UnicodeBidi::BidiOverride, Direction::Rtl, false, 2, 0);
    let mut host = DeterministicShaper { em: 1. };
    let p = Prepared::new(
        &items,
        &[TextStyle::default()],
        Settings::default(),
        &mut host,
    )
    .unwrap();
    assert_eq!(
        p.layout(&mut host, None)[0]
            .glyphs
            .iter()
            .map(|g| g.source.start)
            .collect::<Vec<_>>(),
        [1, 0]
    );
}

#[test]
fn direct_preparation_refuses_a_cluster_at_paragraph_end() {
    let mut host = support::Contextual {
        invalid_cluster: true,
        ..Default::default()
    };
    let p = Prepared::new(
        &Items::plain("a"),
        &[TextStyle::default()],
        Settings::default(),
        &mut host,
    )
    .unwrap();
    assert_eq!(host.calls, 1);
    assert_eq!(p.shape_failure, Some(ShapeFailure::InvalidReply));
    assert!(p.runs[0].glyphs.is_empty());
}

#[test]
fn direct_paragraph_input_resolves_indent_and_refuses_unmapped_source_text() {
    let mut style = TextStyle::default();
    let mut calc = CalcTable::default();
    style.properties_mut().indent.amount = LengthValue::Calc(calc.insert(CalcExpression {
        fraction: 0.25,
        ..Default::default()
    }));
    let prepare = |style, direction| {
        Prepared::try_new(
            &Items::plain("source"),
            &[style],
            Settings {
                width: px(80.),
                direction,
                ..Default::default()
            },
            &mut DeterministicShaper { em: 1. },
            Some(px(80.)),
            &calc,
        )
    };
    assert_eq!(
        prepare(style.clone(), Direction::Ltr)
            .unwrap()
            .settings
            .indent,
        px(20.)
    );
    assert!(matches!(
        prepare(style.clone(), Direction::Rtl),
        Err(LayoutRefusal::UnlinkedSolver("text-indent"))
    ));
    style.properties_mut().transform.case = TextCase::Lowercase;
    assert!(matches!(
        prepare(style, Direction::Ltr),
        Err(LayoutRefusal::UnlinkedSolver("text-transform"))
    ));
    assert_eq!(
        prepare(TextStyle::default(), Direction::Ltr)
            .unwrap()
            .settings
            .indent,
        px(0.)
    );
}

#[test]
fn paragraph_constructors_return_the_unresolved_property() {
    use exact_text::edit::ParagraphState;
    for property in ["text-indent", "text-transform"] {
        let mut style = TextStyle::default();
        if property == "text-indent" {
            style.properties_mut().indent.amount = LengthValue::Calc(CalcId(0));
        } else {
            style.properties_mut().transform.case = TextCase::Uppercase;
        }
        let items = Items::plain("x");
        let mut shaper = DeterministicShaper::default();
        let expected = Some(LayoutRefusal::UnlinkedSolver(property));
        assert_eq!(
            Prepared::new(&items, &[style.clone()], Settings::default(), &mut shaper).err(),
            expected
        );
        assert_eq!(
            ParagraphState::new(
                "x".into(),
                style.clone(),
                Settings::default(),
                Epoch(1),
                &mut shaper,
                None
            )
            .err(),
            expected
        );
        assert_eq!(
            ParagraphState::with_items(
                "x".into(),
                &items,
                vec![style],
                Settings::default(),
                Epoch(1),
                &mut shaper,
                None
            )
            .err(),
            expected
        );
    }
}
#[test]
fn conditionally_hanging_spaces_count_toward_max_content() {
    use WhiteSpace::*;
    let sizes = |text: &str, mode| {
        let style = TextStyle {
            white_space: mode,
            ..Default::default()
        };
        let p = prepare(text, style, 100.);
        let s = &mut DeterministicShaper { em: 1. };
        (p.min_content_width(s), p.max_content_width(s))
    };
    // Spaces that hang before a forced break or the paragraph end count
    // toward max-content and not toward min-content (CSS Text 3 §4.1.3).
    for (text, min, max) in [
        ("The ", 3., 4.),
        (" ", 0., 1.),
        ("  ", 0., 2.),
        ("a   ", 1., 4.),
        ("a \nb ", 1., 2.),
        ("\ta ", 1., 10.),
    ] {
        assert_eq!(sizes(text, PreWrap), (px(min), px(max)), "{text:?}");
    }
    for mode in [Normal, Nowrap, PreLine] {
        assert_eq!(sizes("The ", mode), (px(3.), px(3.)), "{mode:?}");
        assert_eq!(sizes(" ", mode), (px(0.), px(0.)), "{mode:?}");
    }
    assert_eq!(sizes("The ", Pre), (px(4.), px(4.)));
    assert_eq!(sizes("The ", BreakSpaces).1, px(4.));
    let line = &simple("a  ", PreWrap, 100.)[0];
    assert_eq!(
        (line.used, line.max_content_used, line.hanging.is_some()),
        (px(1.), px(3.), true)
    );
    // A space that hangs at a soft wrap hangs unconditionally.
    let soft = &simple("aa bb", PreWrap, 2.)[0];
    assert_eq!(
        (soft.used, soft.max_content_used, soft.hanging.is_some()),
        (px(2.), px(2.), true)
    );
}
