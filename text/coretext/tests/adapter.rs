//! Core Text's typesetter behind the line boundary (LLP 1186 §5.7): the
//! adapter writes the record the engine writes, and each row of the property
//! table is mapped, done around the typesetter, or refused by name.
#![cfg(target_vendor = "apple")]
use exact_layout::*;
use exact_text::{
    items::{ItemKind, Items},
    lines::{Line, Settings},
    whitespace,
};
use exact_text_coretext::{CoreTextShaper, CoreTextTypesetter};
use exact_text_typeset::*;

const GLYPHS: &str = include_str!("corpus/glyphs.tsv");

fn settings(width: f64) -> Settings {
    Settings {
        width: LayoutUnit::from_f64(width, Rounding::Trunc).unwrap(),
        ..Default::default()
    }
}

fn platform(text: &str, style: &TextStyle, settings: &Settings) -> Result<Vec<Line>, Refusal> {
    let styles = [style.clone()];
    let mut typesetter = CoreTextTypesetter::default();
    lines(
        &mut typesetter,
        &Items::plain(text),
        &styles,
        settings,
        None,
    )
}

fn engine(text: &str, style: &TextStyle, settings: &Settings) -> Vec<Line> {
    let styles = [style.clone()];
    let mut typesetter = EngineTypesetter::new(CoreTextShaper::default());
    lines(
        &mut typesetter,
        &Items::plain(text),
        &styles,
        settings,
        None,
    )
    .unwrap()
}

fn sources<'a>(text: &'a str, lines: &[Line]) -> Vec<&'a str> {
    lines.iter().map(|l| &text[l.source.clone()]).collect()
}

fn px(unit: LayoutUnit) -> f64 {
    unit.to_f64()
}

/// A glyph of the system face at the initial size, and its advance.
fn glyph(text: &str) -> (u32, f64) {
    let run = CoreTextShaper::default().shape(&ShapeRequest {
        shared: None,
        paragraph: text,
        target: 0..text.len(),
        context: 0..text.len(),
        font: FontId(0),
        features: FeatureSetId(0),
        level: BidiLevel(0),
        script: Script(0),
        lang: Lang(0),
    });
    (run.glyphs[0].id, run.glyphs[0].advance.into())
}

/// What hit testing reads: the source range of the glyph under a point.
fn hit(lines: &[Line], x: f64, y: f64) -> Option<std::ops::Range<usize>> {
    let line = lines
        .iter()
        .find(|l| px(l.block) <= y && y < px(l.block) + px(l.height))?;
    let under = |g: &&exact_text::lines::PlacedGlyph| {
        px(g.inline) <= x && x < px(g.inline) + f64::from(g.glyph.advance)
    };
    line.glyphs.iter().find(under).map(|g| g.source.clone())
}

/// What selection reads: each line's inline extent of a source range.
fn selection(lines: &[Line], source: std::ops::Range<usize>) -> Vec<(usize, f64, f64)> {
    let mut out = vec![];
    for (i, line) in lines.iter().enumerate() {
        let inside = line
            .glyphs
            .iter()
            .filter(|g| g.source.start < source.end && source.start < g.source.end);
        let extents: Vec<_> = inside
            .map(|g| (px(g.inline), px(g.inline) + f64::from(g.glyph.advance)))
            .collect();
        if let Some(left) = extents.iter().map(|e| e.0).reduce(f64::min) {
            let right = extents.iter().map(|e| e.1).fold(left, f64::max);
            out.push((i, left, right));
        }
    }
    out
}

#[test]
fn a_reader_of_the_record_cannot_tell_who_wrote_it() {
    let two_sizes = {
        let mut items = Items::default();
        items.push_text("Small words then ", 0, 0);
        items.push_text("LARGE WORDS", 17, 1);
        items.push_text(" and small again to the end", 28, 0);
        items
    };
    let large = TextStyle {
        font: FontStyle {
            size: 24.,
            ..Default::default()
        },
        ..Default::default()
    };
    let pre_line = TextStyle {
        white_space: WhiteSpace::PreLine,
        ..Default::default()
    };
    let cases = [
        (
            Items::plain("The quick brown fox jumps over the lazy dog and keeps on running."),
            vec![TextStyle::default()],
            Direction::Ltr,
        ),
        (
            Items::plain("שלום עולם abc def שלום עולם and more text"),
            vec![TextStyle::default()],
            Direction::Rtl,
        ),
        (
            Items::plain("这是一个测试，用于检查换行。这是另一个句子。"),
            vec![TextStyle::default()],
            Direction::Ltr,
        ),
        (
            Items::plain("one  two\nthree   four five\n\nsix"),
            vec![pre_line],
            Direction::Ltr,
        ),
        (two_sizes, vec![TextStyle::default(), large], Direction::Ltr),
        (
            Items::plain("An extra\u{ad}ordinarily long hyphen\u{ad}ated word"),
            vec![TextStyle::default()],
            Direction::Ltr,
        ),
    ];
    let mut platform = CoreTextTypesetter::default();
    let mut engine = EngineTypesetter::new(CoreTextShaper::default());
    for (items, styles, direction) in &cases {
        let flow = whitespace::phase_one(items, styles);
        for width in [70., 120., 200., 1000.] {
            let settings = Settings {
                direction: *direction,
                ..settings(width)
            };
            for breaker in [&mut platform as &mut dyn Typesetter, &mut engine] {
                let lines = lines(breaker, items, styles, &settings, None).unwrap();
                let kept = law(&lines, &flow, styles, *direction);
                assert_eq!(kept, Ok(()), "{:?}", items.text());
                let mut block = LayoutUnit::ZERO;
                for line in &lines {
                    // Lines stack, and each glyph is found again under its
                    // own middle with its own source.
                    assert_eq!(line.block, block);
                    block = block.add(line.height);
                    for g in line.glyphs.iter().filter(|g| g.glyph.advance >= 1.) {
                        let x = px(g.inline) + f64::from(g.glyph.advance) / 2.;
                        let found = hit(&lines, x, px(line.block) + 1.).expect("a glyph");
                        assert_eq!(found, g.source, "at {width} in {:?}", items.text());
                    }
                }
                // Selecting the whole source covers each line's ink and
                // stays in the line's used extent.
                let all = selection(&lines, 0..items.text().len());
                for (i, left, right) in all {
                    let line = &lines[i];
                    let (origin, used) = (px(line.origin), px(line.used));
                    assert!(
                        left >= origin - 1. && right <= origin + used + 1.,
                        "{left}..{right} outside {origin} + {used} at {width} in {:?}",
                        items.text()
                    );
                }
            }
        }
    }
}

#[test]
fn where_both_break_alike_the_records_agree_field_by_field() {
    let text = "The quick brown fox jumps over the lazy dog and keeps on running.";
    let style = TextStyle::default();
    for width in [90., 120., 200., 320.] {
        let platform = platform(text, &style, &settings(width)).unwrap();
        let engine = engine(text, &style, &settings(width));
        assert_eq!(platform.len(), engine.len(), "at {width}");
        for (a, b) in platform.iter().zip(&engine) {
            assert_eq!(
                (&a.bytes, &a.source, a.forced, a.origin, a.used, &a.hanging),
                (&b.bytes, &b.source, b.forced, b.origin, b.used, &b.hanging)
            );
            assert_eq!(a.glyphs.len(), b.glyphs.len());
            for (a, b) in a.glyphs.iter().zip(&b.glyphs) {
                assert_eq!(
                    (a.glyph.id, a.glyph.cluster, &a.source, a.inline),
                    (b.glyph.id, b.glyph.cluster, &b.source, b.inline)
                );
                assert_eq!(a.glyph.advance.to_bits(), b.glyph.advance.to_bits());
            }
        }
    }
}

/// `line-height: normal` is the platform's: the authored face's ascent and
/// descent, each rounded to a pixel, and its leading, whatever face Core
/// Text substitutes on the line. An authored line height is CSS's.
#[test]
fn a_lines_box_is_the_authored_faces_as_the_platform_measures_it() {
    let style = TextStyle::default();
    let lines = platform("Latin then ไทย then 👍 then latin", &style, &settings(80.)).unwrap();
    assert!(lines.len() > 2);
    for line in &lines {
        assert_eq!((px(line.height), px(line.baseline)), (18., 15.));
    }
    let authored = TextStyle {
        line_height: Some(LayoutUnit::from_f64(30., Rounding::Trunc).unwrap()),
        ..style
    };
    for line in platform("Two lines of text", &authored, &settings(80.)).unwrap() {
        assert_eq!((px(line.height), px(line.baseline)), (30., 21.));
    }
}

#[test]
fn word_wrapping_is_the_typesetters_and_a_long_word_breaks_at_a_cluster() {
    let text = "Supercalifragilisticexpialidocious x";
    let mut seen = vec![];
    for overflow_wrap in [
        OverflowWrap::Normal,
        OverflowWrap::BreakWord,
        OverflowWrap::Anywhere,
    ] {
        let style = TextStyle {
            overflow_wrap,
            ..Default::default()
        };
        let lines = platform(text, &style, &settings(80.)).unwrap();
        assert!(lines.iter().all(|l| px(l.used) <= 80.));
        seen.push(sources(text, &lines).join("|"));
    }
    assert_eq!(seen[0], "Supercalifr|agilisticex|pialidociou|s x");
    assert!(seen.iter().all(|lines| *lines == seen[0]));
}

#[test]
fn line_break_anywhere_and_break_all_end_lines_at_clusters() {
    let text = "abcdefghij klmnop";
    for style in [
        TextStyle {
            word_break: WordBreak::BreakAll,
            ..Default::default()
        },
        TextStyle {
            line_break: LineBreak::Anywhere,
            ..Default::default()
        },
    ] {
        let lines = platform(text, &style, &settings(40.)).unwrap();
        // The space after a break ends its line and takes no room.
        assert_eq!(sources(text, &lines), ["abcd", "efghij ", "klmn", "op"]);
        assert!(lines.iter().all(|l| px(l.used) <= 40.));
    }
}

#[test]
fn a_taken_soft_hyphen_shows_its_faces_hyphen_and_fits() {
    let text = "An extra\u{ad}ordinarily long hyphen\u{ad}ated word";
    let style = TextStyle::default();
    let (hyphen, advance) = glyph("‐");
    let lines = platform(text, &style, &settings(70.)).unwrap();
    assert_eq!(
        sources(text, &lines),
        [
            "An extra\u{ad}",
            "ordinarily ",
            "long ",
            "hyphen\u{ad}",
            "ated ",
            "word"
        ]
    );
    for line in [&lines[0], &lines[3]] {
        let last = line.glyphs.last().unwrap();
        assert_eq!(last.glyph.id, hyphen);
        assert_eq!(&text[last.source.clone()], "\u{ad}");
        assert!(px(line.used) <= 70.);
        let ink = px(last.inline) + f64::from(last.glyph.advance);
        assert!((ink - px(line.origin) - px(line.used)).abs() < 0.05);
    }
    // A hyphen that does not fit sends the syllable to the next line.
    let narrow = px(lines[0].used) - advance / 2.;
    let narrower = platform(text, &style, &settings(narrow)).unwrap();
    assert_eq!(sources(text, &narrower)[..2], ["An ", "extra\u{ad}"]);
    // A soft hyphen no line ends at shows nothing.
    let wide = platform(text, &style, &settings(1000.)).unwrap();
    assert_eq!(wide.len(), 1);
    assert!(wide[0].glyphs.iter().all(|g| g.glyph.id != hyphen));
    assert_eq!(
        wide[0].glyphs.len(),
        text.chars().filter(|c| *c != '\u{ad}').count()
    );
}

#[test]
fn white_space_is_collapsed_kept_and_hung_around_the_typesetter() {
    let with = |white_space| TextStyle {
        white_space,
        ..Default::default()
    };
    let text = "one   two\n three \t four";
    // Collapsed by the engine's rule: a run of spaces is one, and its
    // source is the whole run.
    let normal = platform(text, &with(WhiteSpace::Normal), &settings(1000.)).unwrap();
    assert_eq!(normal.len(), 1);
    assert_eq!(normal[0].glyphs.len(), "one two three four".len());
    assert_eq!(&text[normal[0].glyphs[3].source.clone()], "   ");
    // No wrapping: one line, however narrow.
    let nowrap = platform(text, &with(WhiteSpace::Nowrap), &settings(30.)).unwrap();
    assert_eq!(nowrap.len(), 1);
    assert!(px(nowrap[0].used) > 30.);
    // Segment breaks kept and spaces collapsed.
    let pre_line = platform(text, &with(WhiteSpace::PreLine), &settings(1000.)).unwrap();
    assert_eq!(sources(text, &pre_line), ["one   two\n", "three \t four"]);
    assert!(pre_line[0].forced && !pre_line[1].forced);
    assert_eq!(pre_line[1].glyphs.len(), "three four".len());
    // Kept whole, a line only at a forced break, tabs at their stops.
    let pre = platform(text, &with(WhiteSpace::Pre), &settings(30.)).unwrap();
    assert_eq!(sources(text, &pre), ["one   two\n", " three \t four"]);
    assert_eq!(pre[0].glyphs.len(), "one   two".len());
    // Kept and wrapped: the spaces a line ends with hang outside its width.
    let pre_wrap = platform("aa   bb   cc", &with(WhiteSpace::PreWrap), &settings(40.)).unwrap();
    assert_eq!(sources("aa   bb   cc", &pre_wrap), ["aa   ", "bb   ", "cc"]);
    let [start, end] = pre_wrap[0].hanging.unwrap();
    assert_eq!(start, pre_wrap[0].origin.add(pre_wrap[0].used));
    assert!(end > start && px(pre_wrap[0].used) <= 40. && pre_wrap[2].hanging.is_none());
    // Spaces at a soft wrap hang unconditionally and take no part in max-content.
    assert_eq!(pre_wrap[0].max_content_used, pre_wrap[0].used);
    assert_eq!(pre_wrap[0].glyphs.len(), 5);
    assert_eq!(
        platform(text, &with(WhiteSpace::BreakSpaces), &settings(40.)),
        Err(Refusal("white-space: break-spaces"))
    );
}

#[test]
fn tabs_stop_at_multiples_of_the_tab_size_from_the_containers_edge() {
    let style = TextStyle {
        white_space: WhiteSpace::Pre,
        ..Default::default()
    };
    let (_, space) = glyph(" ");
    for (tab_size, indent) in [(8., 0.), (4., 0.), (8., 10.)] {
        let settings = Settings {
            tab_size,
            indent: LayoutUnit::from_f64(indent, Rounding::Trunc).unwrap(),
            ..settings(400.)
        };
        let lines = platform("a\tb\tc\nd\te", &style, &settings).unwrap();
        let stop = tab_size * space;
        for (line, expected) in [
            (&lines[0], [0., stop, 2. * stop]),
            (&lines[1], [0., stop, 0.]),
        ] {
            for (glyph, at) in line.glyphs.iter().zip(expected) {
                // The first line's indent moves its text and not the stops.
                let first = glyph.glyph.cluster == 0 || glyph.glyph.cluster == 6;
                let at = if first { px(line.origin) } else { at };
                assert!((px(glyph.inline) - at).abs() < 0.02, "{glyph:?} {at}");
            }
        }
        assert_eq!(px(lines[0].origin), indent);
        assert_eq!(px(lines[1].origin), 0.);
    }
}

/// The typesetter lets a tab that ends a line hang past the offer. The
/// platform's text stack begins the next line with it, and so does the record.
#[test]
fn a_tab_whose_stop_is_past_the_offer_begins_the_next_line() {
    let style = TextStyle {
        white_space: WhiteSpace::PreWrap,
        ..Default::default()
    };
    let (_, space) = glyph(" ");
    let text = "ab\tcd\tef";
    // The first stop is inside the offer and the second is not.
    let lines = platform(text, &style, &settings(8. * space + 30.)).unwrap();
    assert_eq!(sources(text, &lines), ["ab\tcd", "\tef"]);
    assert!((px(lines[1].glyphs[0].inline) - 8. * space).abs() < 0.02);
}

/// The typesetter suggests a break by the paragraph's advances, and the line
/// it makes can be wider. The record holds the longest line that fits.
#[test]
fn a_line_the_typesetter_makes_too_wide_gives_way_to_the_break_before() {
    let text = "「是的。」";
    let mut typesetter = CoreTextTypesetter::default();
    let styles = [TextStyle {
        font: FontStyle {
            size: 17.,
            ..Default::default()
        },
        lang: typesetter.fonts().lang("zh-Hans"),
        ..Default::default()
    }];
    let items = Items::plain(text);
    let mut at = |width: f64| lines(&mut typesetter, &items, &styles, &settings(width), None);
    let whole = at(1000.).unwrap();
    let ink: f64 = whole[0]
        .glyphs
        .iter()
        .map(|g| f64::from(g.glyph.advance))
        .sum();
    // The line is wider than the advances the typesetter suggests by: it
    // sets the opening mark off the line's start, which the record's first
    // glyph carries. Offered a width between the two, the typesetter
    // suggests the whole line.
    let ink = ink - f64::from(whole[0].glyphs[0].glyph.x_offset);
    assert!(px(whole[0].used) > ink + 0.1);
    let between = (ink + px(whole[0].used)) / 2.;
    let lines = at(between).unwrap();
    assert_eq!(sources(text, &lines), ["「是", "的。」"]);
    assert!(lines.iter().all(|l| px(l.used) <= between));
    // A word no narrower line can hold stays, and passes its offer.
    let long = platform("Supercalifragilistic", &styles[0], &settings(2.)).unwrap();
    assert!(long.len() == 20 && long.iter().all(|l| px(l.used) > 2.));
}

#[test]
fn text_indent_moves_and_narrows_the_first_line_only() {
    let text = "The quick brown fox jumps over the lazy dog";
    let style = TextStyle::default();
    let plain = platform(text, &style, &settings(120.)).unwrap();
    let indented = Settings {
        indent: LayoutUnit::from_f64(60., Rounding::Trunc).unwrap(),
        ..settings(120.)
    };
    let lines = platform(text, &style, &indented).unwrap();
    assert_eq!(px(lines[0].origin), 60.);
    assert!(px(lines[0].used) <= 60. && lines[0].bytes.end < plain[0].bytes.end);
    assert!(lines[1..].iter().all(|l| px(l.origin) == 0.));
}

#[test]
fn text_wrap_nowrap_is_one_line_and_a_line_limit_is_the_callers() {
    let text = "The quick brown fox jumps over the lazy dog";
    let nowrap = TextStyle {
        text_wrap: TextWrap::Nowrap,
        ..Default::default()
    };
    assert_eq!(platform(text, &nowrap, &settings(60.)).unwrap().len(), 1);
    // `line-clamp`: the reader stops asking, and what it read is what a
    // reader of every line read first.
    let styles = [TextStyle::default()];
    let items = Items::plain(text);
    let all = platform(text, &styles[0], &settings(60.)).unwrap();
    let mut typesetter = CoreTextTypesetter::default();
    let mut paragraph = typesetter
        .paragraph(&items, &styles, &settings(60.))
        .unwrap();
    let clamped: Vec<_> = (0..2)
        .map(|_| paragraph.next_line(None).unwrap().unwrap())
        .collect();
    assert!(all.len() > 2);
    assert_eq!(clamped[..], all[..2]);
    // A paragraph its reader keeps lays out again at another width as a new
    // paragraph does, with nothing of its typesetter made again.
    for width in [90., 200., 61.] {
        paragraph.rewind(&settings(width));
        let again = rest(paragraph.as_mut(), None).unwrap();
        assert_eq!(again, platform(text, &styles[0], &settings(width)).unwrap());
    }
}

#[test]
fn a_line_beside_an_exclusion_takes_its_free_segment() {
    let text = "The quick brown fox jumps over the lazy dog and keeps on running far";
    let styles = [TextStyle::default()];
    let items = Items::plain(text);
    let unit = |px: f64| LayoutUnit::from_f64(px, Rounding::Trunc).unwrap();
    let mut typesetter = CoreTextTypesetter::default();
    // A float 50 wide and 30 tall at the left.
    let beside = |top: LayoutUnit, _: LayoutUnit| {
        vec![(if px(top) < 30. { unit(50.) } else { unit(0.) }, unit(150.))]
    };
    let lines = lines(
        &mut typesetter,
        &items,
        &styles,
        &settings(150.),
        Some(&beside),
    )
    .unwrap();
    let flow = whitespace::phase_one(&items, &styles);
    assert_eq!(law(&lines, &flow, &styles, Direction::Ltr), Ok(()));
    for line in &lines {
        let beside = px(line.block) < 30.;
        assert_eq!(px(line.origin), if beside { 50. } else { 0. });
        assert!(px(line.used) <= if beside { 100. } else { 150. });
    }
    assert!(lines.iter().any(|l| px(l.block) < 30.) && lines.iter().any(|l| px(l.block) >= 30.));
    // A band with no room moves the first line below it.
    let full = |top: LayoutUnit, _: LayoutUnit| {
        if px(top) < 30. {
            vec![]
        } else {
            vec![(unit(0.), unit(150.))]
        }
    };
    let mut paragraph = typesetter
        .paragraph(&items, &styles, &settings(150.))
        .unwrap();
    let first = paragraph.next_line(Some(&full)).unwrap().unwrap();
    assert!(px(first.block) >= 30. && px(first.block) < 48.);
    drop(paragraph);
    // A band that never ends is refused.
    let never = |_: LayoutUnit, _: LayoutUnit| vec![];
    let mut paragraph = typesetter
        .paragraph(&items, &styles, &settings(150.))
        .unwrap();
    assert_eq!(
        paragraph.next_line(Some(&never)),
        Err(Refusal("exclusions that never end"))
    );
}

#[test]
fn what_the_typesetter_cannot_be_told_is_refused_by_name() {
    let base = TextStyle::default();
    let unit = LayoutUnit::from_f64(1., Rounding::Trunc).unwrap();
    let refused = [
        (
            TextStyle {
                line_break: LineBreak::Loose,
                ..base.clone()
            },
            "line-break",
        ),
        (
            TextStyle {
                line_break: LineBreak::Normal,
                ..base.clone()
            },
            "line-break",
        ),
        (
            TextStyle {
                line_break: LineBreak::Strict,
                ..base.clone()
            },
            "line-break",
        ),
        (
            TextStyle {
                word_break: WordBreak::KeepAll,
                ..base.clone()
            },
            "word-break: keep-all",
        ),
        (
            TextStyle {
                text_wrap: TextWrap::Balance,
                ..base.clone()
            },
            "text-wrap: balance",
        ),
        (
            TextStyle {
                white_space: WhiteSpace::BreakSpaces,
                ..base.clone()
            },
            "white-space: break-spaces",
        ),
        (
            TextStyle {
                letter_spacing: unit,
                ..base.clone()
            },
            "letter-spacing",
        ),
        (
            TextStyle {
                word_spacing: unit,
                ..base.clone()
            },
            "letter-spacing",
        ),
        (
            TextStyle {
                text_align: TextAlign::Justify,
                ..base.clone()
            },
            "text-align: justify",
        ),
        (
            TextStyle {
                unicode_bidi: UnicodeBidi::BidiOverride,
                ..base.clone()
            },
            "unicode-bidi",
        ),
        (
            TextStyle {
                unicode_bidi: UnicodeBidi::Plaintext,
                ..base.clone()
            },
            "unicode-bidi",
        ),
    ];
    for (style, name) in refused {
        assert_eq!(
            platform("some text", &style, &settings(100.)),
            Err(Refusal(name))
        );
    }
    for (properties, name) in [
        (
            TextProperties {
                indent: TextIndent {
                    amount: LengthValue::Percent(0.25),
                    ..Default::default()
                },
                ..Default::default()
            },
            "text-indent",
        ),
        (
            TextProperties {
                tab_size: Some(TabSize::Length(unit)),
                ..Default::default()
            },
            "tab-size",
        ),
        (
            TextProperties {
                transform: TextTransform {
                    full_width: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            "text-transform",
        ),
        (
            TextProperties {
                line_height_number: Some(1.5),
                ..Default::default()
            },
            "line-height",
        ),
    ] {
        let style = TextStyle {
            properties: Some(properties.into()),
            ..base.clone()
        };
        assert_eq!(
            platform("some text", &style, &settings(100.)),
            Err(Refusal(name))
        );
    }
    // Two wrapping rules in one paragraph, an inline box and an atomic inline.
    let mut typesetter = CoreTextTypesetter::default();
    let mut refuse = |items: &Items, styles: &[TextStyle]| {
        lines(&mut typesetter, items, styles, &settings(100.), None).unwrap_err()
    };
    let nowrap = TextStyle {
        white_space: WhiteSpace::Nowrap,
        ..base.clone()
    };
    let mut mixed = Items::default();
    mixed.push_text("wraps ", 0, 0);
    mixed.push_text("does not", 6, 1);
    assert_eq!(
        refuse(&mixed, &[base.clone(), nowrap]),
        Refusal("mixed wrapping in one paragraph")
    );
    let node = NodeKey {
        index: 7,
        generation: 0,
    };
    let mut boxed = Items::default();
    boxed.push(
        ItemKind::InlineBoxStart {
            node,
            direction: Direction::Ltr,
            continuation: false,
            padding_start: unit,
            border_start: LayoutUnit::ZERO,
            margin_start: LayoutUnit::ZERO,
            vertical_align: VerticalAlign::Baseline,
            paint_only: false,
        },
        0..0,
        0,
    );
    boxed.push_text("boxed", 0, 0);
    assert_eq!(
        refuse(&boxed, std::slice::from_ref(&base)),
        Refusal("inline box")
    );
    let mut atomic = Items::plain("before ");
    atomic.push(
        ItemKind::AtomicInline {
            node,
            width: unit,
            height: unit,
            baseline: unit,
            vertical_align: VerticalAlign::Baseline,
            out_of_flow: false,
        },
        7..7,
        0,
    );
    assert_eq!(
        refuse(&atomic, std::slice::from_ref(&base)),
        Refusal("inline box")
    );
    // The engine breaks every one of them.
    let mut engine = EngineTypesetter::new(CoreTextShaper::default());
    assert!(lines(&mut engine, &atomic, &[base], &settings(100.), None).is_ok());
}

/// Seed: a line that leaves its last cluster in no line. The record's law,
/// which either implementation's reader may assert, refuses it.
#[test]
fn seeded_a_line_that_drops_a_cluster_is_refused() {
    let text = "The quick brown fox jumps over the lazy dog";
    let mut lines = platform(text, &TextStyle::default(), &settings(100.)).unwrap();
    let styles = [TextStyle::default()];
    let flow = whitespace::phase_one(&Items::plain(text), &styles);
    assert_eq!(law(&lines, &flow, &styles, Direction::Ltr), Ok(()));
    lines[0].bytes.end -= 1;
    let refusal = law(&lines, &flow, &styles, Direction::Ltr).unwrap_err();
    assert!(refusal.starts_with("line 0 has source"), "{refusal}");
}

fn with(white_space: WhiteSpace) -> TextStyle {
    TextStyle {
        white_space,
        ..Default::default()
    }
}

/// The fields of a record that say where its text is and what it maps to.
type Placed = (u32, u32, std::ops::Range<usize>, LayoutUnit, u32, u32, u32);
fn placed(lines: &[Line]) -> Vec<(std::ops::Range<usize>, bool, Vec<Placed>)> {
    let glyph = |g: &exact_text::lines::PlacedGlyph| {
        let bits = [g.glyph.advance, g.glyph.x_offset, g.glyph.y_offset].map(f32::to_bits);
        let (id, cluster) = (g.glyph.id, g.glyph.cluster);
        (
            id,
            cluster,
            g.source.clone(),
            g.inline,
            bits[0],
            bits[1],
            bits[2],
        )
    };
    let line = |l: &Line| {
        (
            l.bytes.clone(),
            l.forced,
            l.glyphs.iter().map(glyph).collect(),
        )
    };
    lines.iter().map(line).collect()
}

/// `"a\n  b"`, `white-space: pre-wrap`, 200 px: the first line ends at the
/// break and is forced, and the second begins with its two spaces.
#[test]
fn a_forced_break_keeps_the_next_lines_indentation() {
    let (text, style) = ("a\n  b", with(WhiteSpace::PreWrap));
    let lines = platform(text, &style, &settings(200.)).unwrap();
    assert_eq!(sources(text, &lines), ["a\n", "  b"]);
    assert!(lines[0].forced && !lines[1].forced);
    assert!(lines[1].text_ranges.is_empty());
    let second = lines[1].glyphs.iter().map(|g| &text[g.source.clone()]);
    assert_eq!(second.collect::<Vec<_>>(), [" ", " ", "b"]);
    let (_, space) = glyph(" ");
    assert!((px(lines[1].glyphs[2].inline) - 2. * space).abs() < 0.02);
    assert_eq!(
        placed(&lines),
        placed(&engine(text, &style, &settings(200.)))
    );
    // A break inside a word leaves the spaces after it to end its line, as
    // before; a forced break does not.
    let broken = platform("abcdefghij  k\n  l", &style, &settings(40.)).unwrap();
    let text = "abcdefghij  k\n  l";
    assert_eq!(sources(text, &broken).last(), Some(&"  l"));
    assert!(broken[broken.len() - 2].forced);
}

/// `"a\tb"`, `white-space: pre`, 200 px: `a` is `0..1`, a hit on `a` does
/// not include the tab, and selecting the tab highlights no letter. A
/// control character that breaks the line is likewise its own.
#[test]
fn a_tab_and_a_break_have_their_own_source_ranges() {
    let (text, style) = ("a\tb", with(WhiteSpace::Pre));
    let lines = platform(text, &style, &settings(200.)).unwrap();
    let a = &lines[0].glyphs[0];
    assert_eq!(a.source, 0..1);
    assert_eq!(hit(&lines, px(a.inline) + 1., 1.), Some(0..1));
    assert_eq!(selection(&lines, 1..2), []);
    assert_eq!(selection(&lines, 0..2).len(), 1);
    assert_eq!(
        placed(&lines),
        placed(&engine(text, &style, &settings(200.)))
    );
    for control in ['\n', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'] {
        let text = format!("ab  cd{control}e");
        let lines = platform(&text, &style, &settings(200.)).unwrap();
        assert_eq!(lines.len(), 2, "{control:?}");
        assert!(lines[0].forced && lines[0].source == (0..6 + control.len_utf8()));
        assert_eq!(lines[0].glyphs.last().unwrap().source, 5..6, "{control:?}");
        assert_eq!(
            selection(&lines, 6..6 + control.len_utf8()),
            [],
            "{control:?}"
        );
        let engine = engine(&text, &style, &settings(200.));
        assert_eq!(placed(&lines), placed(&engine), "{control:?}");
    }
    // An authored directional mark is a glyphless interval of its own, and
    // no glyph's. A character that joins or breaks text and draws nothing
    // is no item of its own: it stays in the cluster before it, as the
    // engine's record has it.
    let text = "a\u{200e}b\u{200b}c\u{2060}d";
    let lines = platform(text, &style, &settings(200.)).unwrap();
    let found: Vec<_> = lines[0].glyphs.iter().map(|g| g.source.clone()).collect();
    assert_eq!(found, [0..1, 4..8, 8..12, 12..13]);
    let ranges: Vec<_> = lines[0]
        .text_ranges
        .iter()
        .map(|r| r.range.source.clone())
        .collect();
    assert_eq!(ranges, [1..4]);
    let styles = [style.clone()];
    let flow = whitespace::phase_one(&Items::plain(text), &styles);
    assert_eq!(law(&lines, &flow, &styles, Direction::Ltr), Ok(()));
    assert_eq!(
        placed(&lines),
        placed(&engine(text, &style, &settings(200.)))
    );
}

/// `"An extra\u{ad}ordinarily long hyphen\u{ad}ated word"`, the default
/// style, 70 px: the hyphen's glyph has the soft hyphen's own source cell,
/// and the glyph before it ends where the soft hyphen begins.
#[test]
fn a_taken_soft_hyphens_cell_is_its_glyphs_alone() {
    let text = "An extra\u{ad}ordinarily long hyphen\u{ad}ated word";
    let style = TextStyle::default();
    let lines = platform(text, &style, &settings(70.)).unwrap();
    for (line, soft) in [(&lines[0], 8..10), (&lines[3], 32..34)] {
        let [.., before, hyphen] = &line.glyphs[..] else {
            panic!("a line of a letter and a hyphen")
        };
        assert_eq!(hyphen.source, soft);
        assert_eq!(before.source, soft.start - 1..soft.start);
        // Selecting the soft hyphen highlights its hyphen and no letter.
        let selected = selection(std::slice::from_ref(line), soft);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].1, px(hyphen.inline));
        assert!((selected[0].2 - px(line.origin) - px(line.used)).abs() < 0.05);
    }
    assert_eq!(
        placed(&lines),
        placed(&engine(text, &style, &settings(70.)))
    );
    // One that is not taken draws nothing and stays in the cluster before
    // it, as the engine's record has it.
    let wide = platform(text, &style, &settings(1000.)).unwrap();
    assert_eq!(wide[0].glyphs[7].source, 7..10);
    assert_eq!(
        placed(&wide),
        placed(&engine(text, &style, &settings(1000.)))
    );
}

/// `"a \u{2028}b"`, `white-space: normal`, 200 px: the space the line removes
/// before its forced break belongs to no letter. `a` is `0..1`, and
/// selecting the space highlights nothing.
#[test]
fn a_space_removed_before_a_forced_break_is_no_letters() {
    let style = TextStyle::default();
    for (text, space) in [("a \u{2028}b", 1..2), ("a  \u{2028}b  ", 1..3)] {
        let lines = platform(text, &style, &settings(200.)).unwrap();
        assert!(lines[0].forced && lines[0].source == (0..space.end + 3));
        let a = &lines[0].glyphs[0];
        assert_eq!((lines[0].glyphs.len(), &a.source), (1, &(0..1)), "{text:?}");
        assert_eq!(hit(&lines, px(a.inline) + 1., 1.), Some(0..1));
        assert_eq!(selection(&lines, space.clone()), [], "{text:?}");
        assert_eq!(selection(&lines, 0..space.end).len(), 1);
        let engine = engine(text, &style, &settings(200.));
        assert_eq!(placed(&lines), placed(&engine), "{text:?}");
    }
    // A space the line keeps is its own glyph's, and ends at the break.
    let (text, style) = ("a \u{2028}b", with(WhiteSpace::PreWrap));
    let lines = platform(text, &style, &settings(200.)).unwrap();
    let found: Vec<_> = lines[0].glyphs.iter().map(|g| g.source.clone()).collect();
    assert_eq!(found, [0..1, 1..2]);
    assert_eq!(
        placed(&lines),
        placed(&engine(text, &style, &settings(200.)))
    );
}

/// `"ab\u{ad} WWW"`, 50 px: Core Text ends the first line after the space,
/// and the word goes on in the same text item, so the line shows the soft
/// hyphen's glyph after `b`. Its used width is the three advances. The space
/// is removed under `normal` and hangs past the hyphen under `pre-wrap`.
#[test]
fn a_soft_hyphen_before_a_space_shows_its_hyphen_where_the_word_goes_on() {
    let text = "ab\u{ad} WWW";
    for style in [TextStyle::default(), with(WhiteSpace::PreWrap)] {
        let lines = platform(text, &style, &settings(50.)).unwrap();
        assert_eq!(sources(text, &lines), ["ab\u{ad} ", "WWW"]);
        let first = &lines[0].glyphs;
        let found: Vec<_> = first.iter().map(|g| g.source.clone()).collect();
        let hyphen = first[2].glyph.advance;
        let ink = glyph("a").1 + glyph("b").1 + f64::from(hyphen);
        assert!(
            (px(lines[0].used) - ink).abs() < 0.02,
            "{:?}",
            lines[0].used
        );
        assert_eq!(px(first[2].inline), px(lines[0].used) - f64::from(hyphen));
        if style.white_space == WhiteSpace::PreWrap {
            assert_eq!(found, [0..1, 1..2, 2..4, 4..5]);
            let [start, end] = lines[0].hanging.expect("a hanging space");
            assert_eq!((start, first[3].inline), (lines[0].used, lines[0].used));
            assert!((px(end) - px(start) - f64::from(first[3].glyph.advance)).abs() < 0.02);
        } else {
            assert_eq!(found, [0..1, 1..2, 2..4]);
            assert_eq!(lines[0].hanging, None);
        }
        let engine = engine(text, &style, &settings(50.));
        assert_eq!(lines[0].discretionary, Some(2));
        assert_eq!(engine[0].discretionary, Some(2));
        assert_eq!(placed(&lines), placed(&engine));
    }
}

/// `" a"`, 200 px. Under `white-space: normal` the space that begins a line
/// is removed (CSS Text 3 §4.1.2): the typesetter breaks what follows it, and
/// `a` stands at the line's start with source `1..2`, as in the engine's
/// record. Under `pre-wrap` the space is indentation. So after a forced
/// break, and on a right-to-left line.
#[test]
fn a_collapsible_space_that_begins_a_line_is_removed() {
    let rtl = Direction::Rtl;
    for (text, direction) in [
        (" a", Direction::Ltr),
        ("a\u{2028} b", Direction::Ltr),
        (" \u{2028} a ", Direction::Ltr),
        (" ", Direction::Ltr),
        (" אבג", rtl),
    ] {
        for style in [TextStyle::default(), with(WhiteSpace::PreWrap)] {
            let settings = Settings {
                direction,
                ..settings(200.)
            };
            let lines = platform(text, &style, &settings).unwrap();
            let engine = engine(text, &style, &settings);
            assert_eq!(placed(&lines), placed(&engine), "{text:?}");
            let styles = [style];
            let flow = whitespace::phase_one(&Items::plain(text), &styles);
            assert_eq!(law(&lines, &flow, &styles, direction), Ok(()), "{text:?}");
        }
    }
    let lines = platform(" a", &TextStyle::default(), &settings(200.)).unwrap();
    let a = &lines[0].glyphs[0];
    let found = (lines[0].glyphs.len(), &a.source, a.inline);
    assert_eq!(found, (1, &(1..2), LayoutUnit::ZERO));
    assert!((px(lines[0].used) - glyph("a").1).abs() < 0.02);
    assert_eq!(selection(&lines, 0..1), []);
    // The removed space takes no part in the fit: a word as wide as the
    // line stays on the paragraph's first line.
    let word = 3. * glyph("W").1;
    let lines = platform(" WWW", &TextStyle::default(), &settings(word + 0.5)).unwrap();
    assert_eq!(sources(" WWW", &lines), [" WWW"]);
}

/// `pre-wrap`: before a forced break or the paragraph's end, preserved
/// spaces hang only as far as they do not fit (CSS Text 3 §4.1.3). The
/// record is the engine's: `used` is the line's ink, `hanging` is the
/// spaces' interval, and the part of them that fits takes part in the
/// line's alignment. On a right-to-left line the spaces stand before the
/// text, which ends at the line's edge.
#[test]
fn preserved_spaces_before_a_forced_break_are_placed_as_the_engine_places_them() {
    let cases = [
        ("a  \u{2028}b  ", Direction::Ltr),
        ("aaa      \u{2028}b", Direction::Ltr),
        ("אבג  \u{2028}דה  ", Direction::Rtl),
    ];
    let aligns = [
        TextAlign::Start,
        TextAlign::Left,
        TextAlign::Right,
        TextAlign::Center,
    ];
    for ((text, direction), text_align) in cases.into_iter().flat_map(|c| aligns.map(|a| (c, a))) {
        let style = TextStyle {
            text_align,
            ..with(WhiteSpace::PreWrap)
        };
        for width in [200., 40.] {
            let settings = Settings {
                direction,
                ..settings(width)
            };
            let ours = platform(text, &style, &settings).unwrap();
            let theirs = engine(text, &style, &settings);
            let at = format!("{text:?} {text_align:?} at {width}");
            assert_eq!(placed(&ours), placed(&theirs), "{at}");
            for (a, b) in ours.iter().zip(&theirs) {
                let fields = |l: &Line| {
                    let width = (l.used, l.scrollable_width, l.max_content_used);
                    (l.origin, width, l.hanging)
                };
                assert_eq!(fields(a), fields(b), "{at}");
            }
        }
    }
    let rtl = Settings {
        direction: Direction::Rtl,
        ..settings(200.)
    };
    let lines = platform("אבג  \u{2028}דה  ", &with(WhiteSpace::PreWrap), &rtl).unwrap();
    let last = lines[0].glyphs.last().unwrap();
    assert!((px(last.inline) + f64::from(last.glyph.advance) - 200.).abs() < 0.05);
}

/// Where a reader of the record paints each glyph, from its line's start
/// and baseline: the pen is in `inline` and the glyph's displacement from it
/// in the offsets.
fn paint(lines: &[Line]) -> Vec<(u32, f64, f64)> {
    let mut out = vec![];
    for line in lines {
        for g in &line.glyphs {
            // Each breaker's line box places its own baseline (LLP 1186
            // §5.7); a glyph is painted from it.
            let x = px(g.inline) + f64::from(g.glyph.x_offset);
            let y = px(g.baseline) - px(line.baseline) - f64::from(g.glyph.y_offset);
            out.push((g.glyph.id, x, y));
        }
    }
    out
}

/// How two records of lines that end alike differ to a reader: where each
/// glyph is painted, and its pen, cluster and source; `None` when they do
/// not. A pen is held in 1/64 px and an offset as a 32-bit float.
fn differ(ours: &[Line], theirs: &[Line]) -> Option<String> {
    let (painted, engines) = (paint(ours), paint(theirs));
    if painted.len() != engines.len() {
        return Some(format!("{} glyphs and {}", painted.len(), engines.len()));
    }
    let near = |a: f64, b: f64| (a - b).abs() <= 1. / 64. + 1e-3;
    for (a, b) in painted.iter().zip(&engines) {
        if a.0 != b.0 || !near(a.1, b.1) || (a.2 - b.2).abs() > 1e-3 {
            return Some(format!("painted {a:?} and {b:?}"));
        }
    }
    for (ours, theirs) in ours.iter().zip(theirs) {
        if !near(px(ours.origin), px(theirs.origin)) || !near(px(ours.used), px(theirs.used)) {
            let (a, b) = ((ours.origin, ours.used), (theirs.origin, theirs.used));
            return Some(format!("a line at {a:?} and at {b:?}"));
        }
        for (a, b) in ours.glyphs.iter().zip(&theirs.glyphs) {
            let pens = near(px(a.inline), px(b.inline));
            if !pens || (a.glyph.cluster, &a.source) != (b.glyph.cluster, &b.source) {
                return Some(format!("{a:?} and {b:?}"));
            }
        }
    }
    None
}

/// The rows of the pinned glyph corpus: each fixture's and each paragraph's
/// face, direction and text.
fn pinned() -> Vec<(&'static str, Direction, &'static str, bool)> {
    let mut out = vec![];
    for line in GLYPHS.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let (face, rtl, text) = match fields[..] {
            ["fixture", _, face, level, _, text, ..] => (face, level == "1", text),
            ["paragraph", _, face, direction, text] => (face, direction == "rtl", text),
            _ => continue,
        };
        let direction = if rtl { Direction::Rtl } else { Direction::Ltr };
        out.push((face, direction, text, fields[0] == "paragraph"));
    }
    out
}

/// One row of the corpus through both breakers at one width.
struct Both {
    platform: CoreTextTypesetter,
    engine: EngineTypesetter<CoreTextShaper>,
}
impl Both {
    fn new() -> Self {
        Self {
            platform: CoreTextTypesetter::default(),
            engine: EngineTypesetter::new(CoreTextShaper::default()),
        }
    }
    fn lines(
        &mut self,
        face: &str,
        direction: Direction,
        text: &str,
        width: f64,
    ) -> [Vec<Line>; 2] {
        let mut styles = [TextStyle::default(), TextStyle::default()];
        if face != "system" {
            let pinned = "a pinned face";
            styles[0].font.font = self.platform.fonts().named(face).expect(pinned);
            styles[1].font.font = self.engine.0.borrow_mut().fonts.named(face).expect(pinned);
        }
        let items = Items::plain(text);
        let settings = Settings {
            direction,
            ..settings(width)
        };
        let ours = lines(&mut self.platform, &items, &styles[..1], &settings, None).unwrap();
        let theirs = lines(&mut self.engine, &items, &styles[1..], &settings, None).unwrap();
        let flow = whitespace::phase_one(&items, &styles[..1]);
        let kept = law(&ours, &flow, &styles[..1], direction);
        assert_eq!(kept, Ok(()), "{text:?} at {width}");
        [ours, theirs]
    }
}

/// The pinned glyph corpus through both breakers: every fixture and every
/// paragraph on one line, and each paragraph at the narrower widths where
/// the two end their lines alike. A reader paints either record at the same
/// positions, and reads the same pens, clusters and sources from it.
#[test]
fn a_reader_paints_the_engines_record_and_the_adapters_alike_on_the_pinned_corpus() {
    let mut both = Both::new();
    let (mut compared, mut displaced) = (0, 0);
    let rows = pinned();
    assert_eq!(rows.len(), 24);
    for (face, direction, text, paragraph) in rows {
        let mut widths = vec![100_000.];
        if paragraph {
            widths.extend([60., 90., 120., 160., 200., 260., 320., 400.]);
        }
        for width in widths {
            let [ours, theirs] = both.lines(face, direction, text, width);
            let ends = |lines: &[Line]| lines.iter().map(|l| l.bytes.end).collect::<Vec<_>>();
            if ends(&ours) != ends(&theirs) {
                assert!(width < 100_000., "{text:?} is one line to both");
                continue;
            }
            assert_eq!(differ(&ours, &theirs), None, "{text:?} at {width}");
            compared += 1;
            let glyphs = ours.iter().flat_map(|line| &line.glyphs);
            displaced += glyphs.filter(|g| g.glyph.x_offset.abs() > 0.01).count();
        }
    }
    // The corpus has glyphs that do not stand at their pens, which tell the
    // two fields apart.
    assert!(compared >= 60 && displaced >= 2, "{compared} {displaced}");
}

/// Seeds: a glyph's origin written where its pen belongs, so that a reader
/// counts its displacement twice; and a displacement dropped. Either is a
/// record that paints elsewhere than the engine's.
#[test]
fn seeded_an_origin_in_the_pens_field_is_refused() {
    let mut both = Both::new();
    let [ours, theirs] = both.lines("NotoNastaliqUrdu", Direction::Rtl, "بیت", 100_000.);
    assert_eq!(differ(&ours, &theirs), None);
    let displaced = ours[0]
        .glyphs
        .iter()
        .position(|g| g.glyph.x_offset.abs() > 1.);
    let displaced = displaced.expect("a glyph off its pen");
    let mut seeded = ours.clone();
    let glyph = &mut seeded[0].glyphs[displaced];
    let origin = px(glyph.inline) + f64::from(glyph.glyph.x_offset);
    glyph.inline = LayoutUnit::from_f64(origin, Rounding::Trunc).unwrap();
    assert!(differ(&seeded, &theirs).unwrap().starts_with("painted"));
    let mut seeded = ours.clone();
    seeded[0].glyphs[displaced].glyph.x_offset = 0.;
    assert!(differ(&seeded, &theirs).unwrap().starts_with("painted"));
    // The run's lead dropped from its first advance: the line measures short.
    let mut seeded = ours.clone();
    seeded[0].used = seeded[0]
        .used
        .sub(LayoutUnit::from_f64(9., Rounding::Trunc).unwrap());
    assert!(differ(&seeded, &theirs).unwrap().starts_with("a line at"));
}

/// Seeds: each of the records as it was wrongly written, and a glyph
/// dropped, are records the law refuses.
#[test]
fn seeded_the_laws_refusals() {
    let law = |text: &str, style: &TextStyle, lines: &[Line]| {
        let styles = [style.clone()];
        let flow = whitespace::phase_one(&Items::plain(text), &styles);
        law(lines, &flow, &styles, Direction::Ltr)
    };
    let refused = |text: &str, style: &TextStyle, lines: &[Line], with: &str| {
        let refusal = law(text, style, lines).unwrap_err();
        assert!(refusal.contains(with), "{refusal}");
    };
    // A forced break's line that runs on through the next line's spaces.
    let (text, style) = ("a\n  b", with(WhiteSpace::PreWrap));
    let lines = platform(text, &style, &settings(200.)).unwrap();
    assert_eq!(law(text, &style, &lines), Ok(()));
    let mut seeded = lines.clone();
    (seeded[0].bytes.end, seeded[0].source.end, seeded[0].forced) = (4, 4, false);
    (seeded[1].bytes.start, seeded[1].source.start) = (4, 4);
    seeded[1].glyphs.drain(..2);
    refused(text, &style, &seeded, "line 0 is forced: false");
    seeded[0].forced = true;
    refused(text, &style, &seeded, "line 0 is forced: true");
    // A letter whose source runs on through the space its line removes.
    let (text, style) = ("a \u{2028}b", TextStyle::default());
    let lines = platform(text, &style, &settings(200.)).unwrap();
    assert_eq!(law(text, &style, &lines), Ok(()));
    let mut seeded = lines.clone();
    seeded[0].glyphs[0].source = 0..2;
    refused(
        text,
        &style,
        &seeded,
        "has a glyph whose source holds ' ' at 1",
    );
    // The hyphen dropped where white space follows its soft hyphen and the
    // word goes on; a hyphen shown where the line does not break.
    let text = "ab\u{ad} WWW";
    let lines = platform(text, &style, &settings(50.)).unwrap();
    assert_eq!(law(text, &style, &lines), Ok(()));
    let mut seeded = lines.clone();
    seeded[0].glyphs.retain(|g| g.source != (2..4));
    refused(text, &style, &seeded, "no discretionary glyph at byte 2");
    let hyphen = lines[0].glyphs[2].clone();
    let text = "ab\u{ad}cd";
    let lines = platform(text, &style, &settings(200.)).unwrap();
    assert_eq!(law(text, &style, &lines), Ok(()));
    let mut seeded = lines.clone();
    seeded[0].glyphs[1].source = 1..2;
    seeded[0].glyphs.insert(2, hyphen);
    refused(text, &style, &seeded, "outside a discretionary break");
    // A space that begins a line and is removed, drawn as indentation.
    let text = " a";
    let lines = platform(text, &with(WhiteSpace::PreWrap), &settings(200.)).unwrap();
    assert_eq!(law(text, &with(WhiteSpace::PreWrap), &lines), Ok(()));
    refused(
        text,
        &style,
        &lines,
        "has a glyph whose source holds ' ' at 0",
    );
    // A letter whose source runs on through a tab.
    let (text, style) = ("a\tb", with(WhiteSpace::Pre));
    let lines = platform(text, &style, &settings(200.)).unwrap();
    assert_eq!(law(text, &style, &lines), Ok(()));
    let mut seeded = lines.clone();
    seeded[0].glyphs[0].source = 0..2;
    refused(
        text,
        &style,
        &seeded,
        "has a glyph whose source holds '\\t'",
    );
    // A letter whose source runs on through the hyphen's.
    let text = "An extra\u{ad}ordinarily long hyphen\u{ad}ated word";
    let style = TextStyle::default();
    let lines = platform(text, &style, &settings(70.)).unwrap();
    assert_eq!(law(text, &style, &lines), Ok(()));
    // A line that ends at a soft hyphen and shows no hyphen.
    let mut seeded = lines.clone();
    seeded[0].glyphs.pop();
    refused(
        text,
        &style,
        &seeded,
        "line 0 has no discretionary glyph at byte 8",
    );
    let mut seeded = lines.clone();
    seeded[0].glyphs[7].source = 7..10;
    refused(
        text,
        &style,
        &seeded,
        "line 0 has clusters out of visual order",
    );
    let styles = std::slice::from_ref(&style);
    let flow = whitespace::phase_one(&Items::plain(text), styles);
    let mixed = exact_text_typeset::law(&seeded, &flow, styles, Direction::Rtl).unwrap_err();
    assert!(
        mixed.contains("line 0 has glyphs of 7..10 and of 8..10"),
        "{mixed}"
    );
    // A glyph dropped, two clusters out of visual order, a source that is
    // not its cells', and a line that begins elsewhere.
    let mut seeded = lines.clone();
    seeded[2].glyphs.remove(1);
    refused(text, &style, &seeded, "line 2 has no glyph for 'o' at 22");
    let mut seeded = lines.clone();
    let (a, b) = (
        seeded[2].glyphs[0].source.clone(),
        seeded[2].glyphs[1].source.clone(),
    );
    (seeded[2].glyphs[0].source, seeded[2].glyphs[1].source) = (b, a);
    refused(
        text,
        &style,
        &seeded,
        "line 2 maps the glyph of byte 21 to source",
    );
    let mut seeded = lines.clone();
    seeded[0].glyphs[8].source = 8..9;
    refused(
        text,
        &style,
        &seeded,
        "extends a discretionary glyph beyond its source",
    );
    let mut seeded = lines.clone();
    seeded[1].bytes.start += 1;
    refused(text, &style, &seeded, "line 1 holds bytes");
}
