//! The place rule (LLP 1186): an out-of-flow box's place is no content of
//! its line.
use exact_layout::*;
use exact_text::{
    items::{ItemKind, Items, PlaceRule},
    lines::{Line, LineCursor, Prepared, Settings},
};

fn px(n: f64) -> LayoutUnit {
    LayoutUnit::from_f64(n, Rounding::NearestAway).unwrap()
}

/// A paragraph drawn from a pattern, in lines of `width` one-unit advances:
/// `P` is an out-of-flow box's place, `W` one whose own `white-space` is
/// not the paragraph's, `A` an atomic inline with a fragment, `~` a soft
/// hyphen. Brackets mark the edges of an inline box.
fn drawn(pattern: &str, mode: WhiteSpace, direction: Direction, width: f64) -> Vec<Line> {
    seeded(pattern, mode, direction, width, None)
}

/// The same paragraph with a part of the rule left out (a seed), which only
/// a development build can do.
fn seeded(
    pattern: &str,
    mode: WhiteSpace,
    direction: Direction,
    width: f64,
    omitted: Option<PlaceRule>,
) -> Vec<Line> {
    let other = match mode {
        WhiteSpace::Normal | WhiteSpace::Nowrap | WhiteSpace::PreLine => WhiteSpace::PreWrap,
        _ => WhiteSpace::Normal,
    };
    let styles = [mode, other].map(|white_space| TextStyle {
        white_space,
        ..Default::default()
    });
    let settings = Settings {
        width: px(width),
        direction,
        #[cfg(debug_assertions)]
        omitted,
        ..Default::default()
    };
    #[cfg(not(debug_assertions))]
    let _ = omitted;
    let mut shaper = DeterministicShaper { em: 1. };
    Prepared::new(
        &items_for(pattern, direction),
        &styles,
        settings,
        &mut shaper,
    )
    .unwrap()
    .layout(&mut shaper, None)
}

fn items_for(pattern: &str, direction: Direction) -> Items {
    padded_items(pattern, direction, LayoutUnit::ZERO)
}

fn padded_items(pattern: &str, direction: Direction, padding_end: LayoutUnit) -> Items {
    let mut items = Items::default();
    let mut source = 0;
    let mut text = String::new();
    let mut node = 0;
    let mut boxes = Vec::new();
    for ch in pattern.chars().chain(['\0']) {
        if !matches!(ch, 'P' | 'W' | 'A' | '[' | ']' | '\0') {
            text.push(if ch == '~' { '\u{ad}' } else { ch });
            continue;
        }
        if !text.is_empty() {
            items.push_text(&text, source, 0);
            source += text.len();
            text.clear();
        }
        if ch == '\0' {
            break;
        }
        let key = NodeKey {
            index: node,
            generation: 0,
        };
        let item = match ch {
            '[' => {
                boxes.push(key);
                ItemKind::InlineBoxStart {
                    node: key,
                    direction,
                    continuation: false,
                    padding_start: LayoutUnit::ZERO,
                    border_start: LayoutUnit::ZERO,
                    margin_start: LayoutUnit::ZERO,
                    vertical_align: VerticalAlign::Baseline,
                    paint_only: padding_end == LayoutUnit::ZERO,
                }
            }
            ']' => ItemKind::InlineBoxEnd {
                node: boxes.pop().unwrap(),
                padding_end,
                border_end: LayoutUnit::ZERO,
                margin_end: LayoutUnit::ZERO,
            },
            _ => ItemKind::AtomicInline {
                node: key,
                width: LayoutUnit::ZERO,
                height: LayoutUnit::ZERO,
                baseline: LayoutUnit::ZERO,
                vertical_align: VerticalAlign::Baseline,
                out_of_flow: ch != 'A',
            },
        };
        items.push(item, source..source, usize::from(ch == 'W'));
        node += 1;
    }
    assert!(boxes.is_empty());
    items
}

/// What a seed must change: the lines with the part of the rule left out,
/// in a development build; a release build cannot leave one out.
fn without(
    rule: PlaceRule,
    pattern: &str,
    mode: WhiteSpace,
    direction: Direction,
    width: f64,
) -> Option<Vec<Line>> {
    cfg!(debug_assertions).then(|| seeded(pattern, mode, direction, width, Some(rule)))
}

#[test]
fn a_space_after_a_space_collapses_across_a_place() {
    let (mode, ltr) = (WhiteSpace::Normal, Direction::Ltr);
    let lines = drawn("a P b", mode, ltr, 100.);
    assert_eq!((lines.len(), lines[0].used), (1, px(3.)));
    // Seed: collapsing that stops at the place keeps both spaces.
    if let Some(lines) = without(PlaceRule::Collapsing, "a P b", mode, ltr, 100.) {
        assert_eq!(lines[0].used, px(4.));
    }
}

#[test]
fn a_leading_space_is_removed_past_a_place() {
    let (mode, ltr) = (WhiteSpace::Normal, Direction::Ltr);
    let lines = drawn("P XXX", mode, ltr, 100.);
    assert_eq!(
        (lines[0].used, lines[0].atomics[0].inline),
        (px(3.), px(0.))
    );
    // Seed: a trim that stops at the place keeps the space as content.
    if let Some(lines) = without(PlaceRule::LeadingTrim, "P XXX", mode, ltr, 100.) {
        assert_eq!(lines[0].used, px(4.));
    }
}

#[test]
fn a_trailing_space_is_removed_whatever_the_place_says() {
    let (mode, ltr) = (WhiteSpace::Normal, Direction::Ltr);
    // The place's own `white-space` preserves; its paragraph's collapses.
    let lines = drawn("XXX W", mode, ltr, 100.);
    assert_eq!((lines[0].used, lines[0].hanging), (px(3.), None));
    assert_eq!(lines[0].atomics[0].inline, px(3.));
    // Seed: a trim that reads the place's style hangs the space.
    if let Some(lines) = without(PlaceRule::TrailingTrim, "XXX W", mode, ltr, 100.) {
        assert_eq!(lines[0].hanging, Some([px(3.), px(4.)]));
    }
}

#[test]
fn white_space_kept_before_a_last_place_is_reset() {
    let (mode, rtl) = (WhiteSpace::PreWrap, Direction::Rtl);
    // A space, the place and a space stand between two words of the other
    // direction, and end the first of two lines.
    let lines = drawn("XXX P XXX", mode, rtl, 4.25);
    assert_eq!(lines.len(), 2);
    // Both spaces hang at the paragraph's level, left of the word, the
    // place between them.
    assert_eq!(lines[0].hanging, Some([px(-0.75), px(1.25)]));
    assert_eq!(lines[0].atomics[0].inline, px(0.25));
    // Seed: a reset that the place ends leaves the first space and the
    // place beside the word, on its right.
    if let Some(lines) = without(PlaceRule::Reset, "XXX P XXX", mode, rtl, 4.25) {
        assert_eq!(lines[0].atomics[0].inline, px(4.25));
    }
}

#[test]
fn a_wrap_falls_on_either_side_of_a_place() {
    let (mode, ltr) = (WhiteSpace::Normal, Direction::Ltr);
    // The line fits with the space before the place: the place stays.
    let fits = drawn("XXX XX PXXX", mode, ltr, 7.25);
    assert_eq!((fits[0].bytes.clone(), fits[0].atomics.len()), (0..10, 1));
    // It does not: the place starts the next line.
    let lines = drawn("XXX XX PXXX", mode, ltr, 6.25);
    assert_eq!((lines[0].bytes.clone(), lines[0].atomics.len()), (0..7, 0));
    assert_eq!(lines[1].atomics[0].inline, px(0.));
    // An atomic inline with a fragment is content, and wraps as content.
    let atomic = drawn("XXX XX AXXX", mode, ltr, 6.25);
    assert_eq!(atomic[0].bytes, 0..7);
    // Seed: a wrap only after the place takes the word before it along.
    if let Some(lines) = without(PlaceRule::Wrap, "XXX XX PXXX", mode, ltr, 6.25) {
        assert_eq!(lines[0].bytes, 0..4);
    }
}

#[test]
fn a_soft_hyphen_taken_before_a_place_draws_its_hyphen() {
    let (mode, ltr) = (WhiteSpace::Normal, Direction::Ltr);
    let lines = drawn("XXX XX~PXXX", mode, ltr, 7.25);
    assert_eq!((lines.len(), lines[0].used), (2, px(7.)));
    // The same line with no place in it.
    assert_eq!(drawn("XXX XX~XXX", mode, ltr, 7.25)[0].used, px(7.));
    // Seed: a hyphen read only at the line's last cell is hidden.
    if let Some(lines) = without(PlaceRule::SoftHyphen, "XXX XX~PXXX", mode, ltr, 7.25) {
        assert_eq!(lines[0].used, px(6.));
    }
}

#[test]
fn places_that_end_a_paragraph_stay_when_the_line_fits_without_the_space() {
    let ltr = Direction::Ltr;
    // The collapsible space is removed as if the place were not there.
    let lines = drawn("XXX P", WhiteSpace::Normal, ltr, 3.75);
    assert_eq!((lines.len(), lines[0].atomics[0].inline), (1, px(3.)));
    // A hanging space that does not fit: the place leaves the line.
    let lines = drawn("XXX P", WhiteSpace::PreWrap, ltr, 3.75);
    assert_eq!((lines.len(), lines[0].atomics.len()), (2, 0));
    // A word that overflows: the place leaves the line.
    let lines = drawn("XXXXX P", WhiteSpace::Normal, ltr, 3.75);
    assert_eq!((lines.len(), lines[0].atomics.len()), (2, 0));
}

#[test]
fn a_place_after_a_hanging_space_starts_a_line_that_fit() {
    let (mode, ltr) = (WhiteSpace::PreWrap, Direction::Ltr);
    // The line fits before the space: the place and the space after it
    // start the next line.
    let lines = drawn("XXX XX P XXX", mode, ltr, 6.25);
    assert_eq!((lines[0].bytes.clone(), lines[0].atomics.len()), (0..7, 0));
    // The word overflows: the white space stays whole, the place in it.
    let lines = drawn("XXXXXXX P XXX", mode, ltr, 6.25);
    assert_eq!((lines[0].bytes.clone(), lines[0].atomics.len()), (0..12, 1));
}

#[test]
fn an_inline_boundary_decides_which_line_gets_a_place_at_a_space() {
    use WhiteSpace::{BreakSpaces, Normal, Nowrap, PreWrap};
    let on_lines = |lines: Vec<Line>| lines.iter().map(|l| l.atomics.len()).collect::<Vec<_>>();
    let ltr = Direction::Ltr;
    for (pattern, mode, width, counts) in [
        ("[XXXXX]P Y", Normal, 4., &[0, 1][..]),
        ("[XXXXX]P Y", Normal, 5., &[1, 0]),
        ("XXXXXP Y", Normal, 4., &[1, 0]),
        ("[XXXXX]P Y", Nowrap, 4., &[1]),
        ("XXXXX [P]Y", Normal, 6., &[0, 1]),
        ("XXXXX [P]P Y", BreakSpaces, 6., &[2, 0]),
        ("[XXXXX P]P Y", PreWrap, 4., &[1, 1]),
        ("[XXXXX P]P YYYYY", PreWrap, 4., &[1, 1, 0]),
    ] {
        assert_eq!(
            on_lines(drawn(pattern, mode, ltr, width)),
            counts,
            "{pattern} {mode:?}"
        );
    }
    if let Some(lines) = without(PlaceRule::Wrap, "[XXXXX]P Y", Normal, ltr, 4.) {
        assert_eq!(on_lines(lines), [1, 0]);
    }
}

#[test]
fn breaks_between_places_stay_in_source_order_with_emergency_wraps() {
    let items = items_for("[X P]P Y", Direction::Ltr);
    let style = TextStyle {
        white_space: WhiteSpace::PreWrap,
        overflow_wrap: OverflowWrap::Anywhere,
        ..Default::default()
    };
    let p = Prepared::new(
        &items,
        &[style],
        Settings::default(),
        &mut DeterministicShaper { em: 1. },
    )
    .unwrap();
    let offsets: Vec<_> = p.breaks.iter().map(|b| b.byte()).collect();
    assert!(offsets.windows(2).all(|w| w[0] < w[1]), "{offsets:?}");
    assert!(offsets.contains(&5));
}

#[test]
fn soft_wrap_keeps_the_edge_of_an_empty_inline_at_its_painted_position() {
    let items = padded_items("X []Y", Direction::Ltr, px(2.));
    for white_space in [WhiteSpace::PreWrap, WhiteSpace::BreakSpaces] {
        let mut shaper = DeterministicShaper { em: 10. };
        let style = TextStyle {
            white_space,
            overflow_wrap: OverflowWrap::Anywhere,
            ..Default::default()
        };
        let settings = Settings {
            width: px(20.),
            ..Default::default()
        };
        let p = Prepared::new(&items, &[style], settings, &mut shaper).unwrap();
        let lines = p.layout(&mut shaper, None);
        assert_eq!(lines.len(), 2, "{white_space:?}");
        let piece = &lines[0].pieces[0];
        assert_eq!((piece.inline, piece.width), (px(20.), px(2.)));
        check_line_breaks(&p, &mut shaper, &lines);
    }
}

#[test]
fn max_content_includes_preserved_space_that_hangs_in_layout() {
    use exact_text::lines::BreakFilter;
    for (pattern, padding, width, fit) in [
        ("XX []", 2., 32., 22.),
        ("XX ", 0., 30., 20.),
        (" ", 0., 10., 0.),
        ("XX \nY", 0., 30., 20.),
    ] {
        let mut shaper = DeterministicShaper { em: 10. };
        let items = padded_items(pattern, Direction::Ltr, px(padding));
        let style = TextStyle {
            white_space: WhiteSpace::PreWrap,
            ..Default::default()
        };
        let mut p = Prepared::new(&items, &[style], Settings::default(), &mut shaper).unwrap();
        assert_eq!(p.layout(&mut shaper, None)[0].used, px(fit), "{pattern:?}");
        assert_eq!(p.max_content_width(&mut shaper), px(width), "{pattern:?}");
        p.set_filter(BreakFilter::MaxContent);
        assert_eq!(
            p.layout(&mut shaper, None)[0].used,
            px(width),
            "{pattern:?}"
        );
    }
}

#[test]
fn a_place_can_wrap_with_the_box_it_opens() {
    for (pattern, width, line) in [
        ("X [P[]]", 15., 1),
        ("X [P[]]", 20., 0),
        ("[X P[]]", 10., 0),
    ] {
        let items = padded_items(pattern, Direction::Ltr, px(5.));
        let mut shaper = DeterministicShaper { em: 10. };
        let settings = Settings {
            width: px(width),
            ..Default::default()
        };
        let p = Prepared::new(&items, &[TextStyle::default()], settings, &mut shaper).unwrap();
        let lines = p.layout(&mut shaper, None);
        assert_eq!(lines.len(), line + 1, "{pattern}");
        assert_eq!(lines[line].atomics.len(), 1);
        check_line_breaks(&p, &mut shaper, &lines);
    }
}

#[test]
fn a_fitting_space_keeps_the_empty_box_before_a_newline() {
    use WhiteSpace::{BreakSpaces, PreWrap};
    for (mode, text, width, count, edge_line, x) in [
        (BreakSpaces, "X ", 20., 3, 0, 20.),
        (BreakSpaces, "X ", 10., 4, 1, 10.),
        (BreakSpaces, "X ", 25., 2, 0, 20.),
        (BreakSpaces, " ", 8., 3, 1, 0.),
        (BreakSpaces, " ", 4., 4, 1, 0.),
        (PreWrap, " ", 10., 3, 0, 10.),
        (PreWrap, " ", 8., 2, 0, 10.),
        (PreWrap, " ", 15., 2, 0, 10.),
        (PreWrap, "  ", 20., 3, 0, 20.),
        (PreWrap, "X ", 20., 2, 0, 20.),
        (PreWrap, "X ", 10., 2, 0, 20.),
        (PreWrap, "X\t", 80., 3, 0, 80.),
        (PreWrap, "X\t\t", 160., 3, 0, 160.),
    ] {
        let items = padded_items(&format!("{text}[]\nY"), Direction::Ltr, px(5.));
        let mut shaper = DeterministicShaper { em: 10. };
        let style = TextStyle {
            white_space: mode,
            overflow_wrap: OverflowWrap::Anywhere,
            ..Default::default()
        };
        let settings = Settings {
            width: px(width),
            ..Default::default()
        };
        let p = Prepared::new(&items, &[style], settings, &mut shaper).unwrap();
        let lines = p.layout(&mut shaper, None);
        assert_eq!(lines.len(), count, "{mode:?} {text:?} {width}");
        assert_eq!(lines[edge_line].pieces.len(), 1, "{width}");
        let piece = &lines[edge_line].pieces[0];
        assert_eq!((piece.inline, piece.width), (px(x), px(5.)));
        assert!(lines[count - 2].forced);
        check_line_breaks(&p, &mut shaper, &lines);
    }
}

fn check_line_breaks(p: &Prepared, shaper: &mut dyn Shaper, lines: &[Line]) {
    let mut job = p.job();
    let mut next = || loop {
        if let std::task::Poll::Ready(line) = job.next(p, shaper, None, &mut Budget::new(1)) {
            break line;
        }
    };
    for line in lines {
        assert_eq!(next().as_ref(), Some(line));
    }
    assert_eq!(next(), None);
    let mut ranges = Vec::new();
    let walk = p
        .core
        .walk_line_ranges(p.offer(), Some(shaper), |r| ranges.push(r));
    assert!(walk.is_exact());
    assert_eq!(ranges.len(), lines.len());
    let mut cursor = LineCursor::default();
    for (range, line) in ranges.iter().zip(lines) {
        assert_eq!(range.bytes, (line.bytes.start, line.bytes.end));
        assert_eq!(range.forced, line.forced);
        assert_eq!(
            p.next_line_exact(&mut cursor, p.offer(), shaper),
            Some(*range)
        );
    }
    assert!(p.next_line_exact(&mut cursor, p.offer(), shaper).is_none());
}

#[test]
fn a_preserved_space_after_an_inline_can_start_a_new_line() {
    use WhiteSpace::{BreakSpaces, Normal, Nowrap, Pre, PreWrap};
    for (left, right, minimum, count) in [
        (Normal, Pre, 20., 2),
        (PreWrap, Pre, 20., 2),
        (Nowrap, Pre, 50., 1),
        (Normal, BreakSpaces, 20., 2),
        (Pre, BreakSpaces, 40., 2),
    ] {
        let mut items = items_for("[XX ]", Direction::Ltr);
        items.push_text(" Y", 3, 1);
        let styles = [left, right].map(|white_space| TextStyle {
            white_space,
            ..Default::default()
        });
        let settings = Settings {
            width: px(20.),
            ..Default::default()
        };
        let mut shaper = DeterministicShaper { em: 10. };
        let p = Prepared::new(&items, &styles, settings, &mut shaper).unwrap();
        assert_eq!(
            p.min_content_width(&mut shaper),
            px(minimum),
            "{left:?} {right:?}"
        );
        assert_eq!(p.max_content_width(&mut shaper), px(50.));
        let lines = p.layout(&mut shaper, None);
        assert_eq!(lines.len(), count, "{left:?} {right:?}");
        check_line_breaks(&p, &mut shaper, &lines);
    }
}

#[test]
fn a_nowrap_separator_must_fit_before_the_following_space_hangs() {
    let mut items = Items::plain("XX ");
    items.push_text("X ", 3, 1);
    items.push_text(" XX", 5, 0);
    let styles = [WhiteSpace::PreWrap, WhiteSpace::Nowrap].map(|white_space| TextStyle {
        white_space,
        ..Default::default()
    });
    for (width, ends) in [(40., &[3, 6, 8][..]), (50., &[6, 8][..])] {
        let mut shaper = DeterministicShaper { em: 10. };
        let settings = Settings {
            width: px(width),
            ..Default::default()
        };
        let p = Prepared::new(&items, &styles, settings, &mut shaper).unwrap();
        let lines = p.layout(&mut shaper, None);
        assert_eq!(lines.iter().map(|l| l.bytes.end).collect::<Vec<_>>(), ends);
        check_line_breaks(&p, &mut shaper, &lines);
    }
}

#[test]
fn kept_spaces_wrap_with_the_owning_edges_on_either_side_of_a_place() {
    for (pattern, width, count, place_line, inline) in [
        (" P[]\nY", 10., 3, 0, 10.),
        (" P[]\nY", 12., 2, 0, 10.),
        (" []P ", 8., 3, 2, 0.),
        (" []P ", 22., 1, 0, 12.),
        ("[ ]P[] ", 8., 3, 1, 2.),
        ("[ ][]P ", 8., 3, 2, 0.),
    ] {
        let items = padded_items(pattern, Direction::Ltr, px(2.));
        let style = TextStyle {
            white_space: WhiteSpace::BreakSpaces,
            ..Default::default()
        };
        let settings = Settings {
            width: px(width),
            ..Default::default()
        };
        let mut shaper = DeterministicShaper { em: 10. };
        let p = Prepared::new(&items, &[style], settings, &mut shaper).unwrap();
        let lines = p.layout(&mut shaper, None);
        assert_eq!(lines.len(), count, "{pattern:?} at {width}");
        assert_eq!(
            lines[place_line].atomics[0].inline,
            px(inline),
            "{pattern:?}"
        );
        check_line_breaks(&p, &mut shaper, &lines);
    }
}

#[test]
fn trailing_inline_padding_contributes_to_the_minimum_in_both_measurements() {
    use exact_text::lines::BreakFilter;
    for white_space in [WhiteSpace::Normal, WhiteSpace::PreLine, WhiteSpace::PreWrap] {
        let mut shaper = DeterministicShaper { em: 10. };
        let items = padded_items("X[ ]X", Direction::Ltr, px(2.));
        let style = TextStyle {
            white_space,
            overflow_wrap: OverflowWrap::Anywhere,
            ..Default::default()
        };
        let mut p = Prepared::new(&items, &[style], Settings::default(), &mut shaper).unwrap();
        let direct = p.min_content_width(&mut shaper);
        p.set_filter(BreakFilter::MinContent);
        let lines = p.layout(&mut shaper, None);
        check_line_breaks(&p, &mut shaper, &lines);
        let minimum = lines
            .iter()
            .map(|line| p.minimum_line_width(line))
            .max()
            .unwrap();
        assert_eq!(minimum, px(12.), "{white_space:?}");
        assert_eq!(direct, minimum, "{white_space:?}");
    }
}
