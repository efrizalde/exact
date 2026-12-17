use exact_text::{bidi, grapheme, linebreak};
use std::{fs, path::PathBuf};

fn full_data(name: &str) -> String {
    let dir = std::env::var_os("EXACT_UCD_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .expect(
            "set EXACT_UCD_DIR to the absolute path of the pinned Unicode 18.0.0 data directory",
        );
    let path = dir.join(format!("{name}.txt"));
    let s = fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!(
            "{}: {err}; set EXACT_UCD_DIR to the pinned Unicode 18.0.0 files",
            path.display()
        )
    });
    assert!(
        s.starts_with(&format!("# {name}-18.0.0.txt")),
        "{}: use the pinned Unicode 18.0.0 files",
        path.display()
    );
    s
}
fn scalar(s: &str) -> char {
    char::from_u32(u32::from_str_radix(s, 16).unwrap()).unwrap()
}
fn segmentation(row: &str, boundaries: impl Fn(&str) -> Vec<usize>) -> bool {
    let mut input = String::new();
    let mut expected = vec![];
    for field in row.split_whitespace() {
        match field {
            "÷" => expected.push(input.len()),
            "×" => (),
            s => input.push(scalar(s)),
        }
    }
    boundaries(&input) == expected
}
fn breaks(name: &str, data: &str, n: usize, boundaries: fn(&str) -> Vec<usize>) {
    let mut count = 0;
    for line in data.lines() {
        let row = line.split('#').next().unwrap().trim();
        if row.is_empty() {
            continue;
        }
        assert!(segmentation(row, boundaries), "{line}");
        count += 1;
    }
    println!("{name}: {count}");
    assert_eq!(count, n);
}
#[test]
fn seeded_grapheme_restart() {
    // A reverse walk should stop as soon as two ordinary characters
    // establish a boundary, even at the end of a very long line.
    for pair in ["ab", "京都", "לו", "كت", "한글"] {
        let mut prefix = pair.chars().rev().chain(std::iter::repeat_n(' ', 65536));
        assert_eq!(grapheme::restart_distance(&mut prefix), 1);
        assert_eq!(prefix.count(), 65536);
    }
    for cluster in [
        "a\u{301}",
        "\u{600}b",
        "\r\n",
        "🇬🇧",
        "👩🏽‍🚀",
        "क्\u{200d}ष",
        "각",
    ] {
        assert_eq!(
            grapheme::restart_distance(cluster.chars().rev()),
            cluster.chars().count(),
            "{cluster}"
        );
    }
}

#[test]
#[ignore = "enumerate every scalar and reachable grapheme state in a release build"]
fn all_grapheme_restarts_forget_the_prefix() {
    use exact_text_tables::{grapheme_break_class, indic_conjunct_break, is_extended_pictographic};
    // One representative for each combination of inputs to advance.
    let mut classes = std::collections::HashMap::new();
    for ch in '\0'..=char::MAX {
        let key = (
            grapheme_break_class(ch),
            indic_conjunct_break(ch),
            is_extended_pictographic(ch),
            matches!(ch, ' '..='~'),
        );
        classes.entry(key).or_insert(ch);
    }
    let mut alphabet: Vec<_> = classes.into_values().collect();
    alphabet.sort_unstable();
    let mut states = vec![grapheme::GraphemeState::default()];
    let mut index = 0;
    while index < states.len() {
        for &ch in &alphabet {
            let mut next = states[index];
            next.advance(ch);
            if !states.contains(&next) {
                states.push(next);
            }
        }
        index += 1;
    }
    let mut pairs = 0;
    for &right in &alphabet {
        let mut fresh = grapheme::GraphemeState::default();
        fresh.advance(right);
        for &left in &alphabet {
            if grapheme::restart_distance([right, left].into_iter()) != 1 {
                continue;
            }
            pairs += 1;
            for mut state in states.iter().copied() {
                state.advance(left);
                assert!(state.advance(right), "joined {left:?} and {right:?}");
                assert_eq!(state, fresh, "prefix changed {left:?} then {right:?}");
            }
        }
    }
    println!(
        "{} classes, {} states, {pairs} restart pairs",
        alphabet.len(),
        states.len()
    );
    assert!(pairs > 0);
}

#[test]
fn grapheme_break() {
    breaks(
        "GraphemeBreakTest",
        include_str!("ucd/GraphemeBreakTest.txt"),
        10,
        grapheme::boundaries,
    );
}
#[test]
fn line_break() {
    breaks(
        "LineBreakTest",
        include_str!("ucd/LineBreakTest.txt"),
        47,
        linebreak::boundaries,
    );
}
fn levels(s: &str) -> Vec<Option<u8>> {
    s.split_whitespace()
        .map(|s| {
            if s == "x" {
                None
            } else {
                Some(s.parse().unwrap())
            }
        })
        .collect()
}
fn order(s: &str) -> Vec<usize> {
    s.split_whitespace().map(|s| s.parse().unwrap()).collect()
}
fn results_match(p: &bidi::Paragraph, expected: &[Option<u8>], indices: &[usize]) -> bool {
    let actual = p.line(0..p.levels.len());
    actual.levels == expected && actual.order == indices
}
fn representative(s: &str) -> char {
    match s {
        "AL" => 'ا',
        "AN" => '١',
        "B" => '\n',
        "BN" => '\u{ad}',
        "CS" => ',',
        "EN" => '0',
        "ES" => '+',
        "ET" => '$',
        "FSI" => '\u{2068}',
        "L" => 'a',
        "LRE" => '\u{202a}',
        "LRI" => '\u{2066}',
        "LRO" => '\u{202d}',
        "NSM" => '\u{300}',
        "ON" => '!',
        "PDF" => '\u{202c}',
        "PDI" => '\u{2069}',
        "R" => 'א',
        "RLE" => '\u{202b}',
        "RLI" => '\u{2067}',
        "RLO" => '\u{202e}',
        "S" => '\t',
        "WS" => ' ',
        _ => panic!("{s}"),
    }
}
fn check_bidi_classes(data: &str, expected: (usize, usize)) {
    let (mut count, mut modes) = (0, 0);
    let (mut lev, mut ord) = (vec![], vec![]);
    for row in data
        .lines()
        .map(|s| s.split('#').next().unwrap().trim())
        .filter(|s| !s.is_empty())
    {
        if let Some(s) = row.strip_prefix("@Levels:") {
            lev = levels(s);
            continue;
        }
        if let Some(s) = row.strip_prefix("@Reorder:") {
            ord = order(s);
            continue;
        }
        let (seq, mask) = row.split_once(';').unwrap();
        let mask: u8 = mask.trim().parse().unwrap();
        let s: String = seq.split_whitespace().map(representative).collect();
        for (i, base) in [None, Some(0), Some(1)].into_iter().enumerate() {
            if mask & (1 << i) != 0 {
                let p = bidi::resolve(&s, base);
                assert!(
                    results_match(&p, &lev, &ord),
                    "{row} base {base:?} expected {lev:?} {ord:?} got {:?}",
                    p.line(0..p.levels.len())
                );
                modes += 1;
            }
        }
        count += 1;
    }
    println!("BidiTest: {count} rows, {modes} paragraph modes");
    assert_eq!((count, modes), expected);
}
fn check_bidi_characters(data: &str, expected: usize) {
    let mut count = 0;
    for row in data
        .lines()
        .map(|s| s.split('#').next().unwrap().trim())
        .filter(|s| !s.is_empty())
    {
        let f: Vec<_> = row.split(';').map(str::trim).collect();
        let s: String = f[0].split_whitespace().map(scalar).collect();
        let b: u8 = f[1].parse().unwrap();
        let p = bidi::resolve(&s, (b < 2).then_some(b));
        assert_eq!(p.base, f[2].parse::<u8>().unwrap(), "{row}");
        assert!(
            results_match(&p, &levels(f[3]), &order(f[4])),
            "{row} got {:?}",
            p.line(0..p.levels.len())
        );
        count += 1;
    }
    println!("BidiCharacterTest: {count}");
    assert_eq!(count, expected);
}
#[test]
fn bidi_classes() {
    check_bidi_classes(include_str!("ucd/BidiTest.txt"), (499, 777));
}
#[test]
fn bidi_characters() {
    check_bidi_characters(include_str!("ucd/BidiCharacterTest.txt"), 191);
}
#[test]
#[ignore = "hourly: requires the pinned Unicode files in EXACT_UCD_DIR"]
fn unicode_full_grapheme_break() {
    let name = "GraphemeBreakTest";
    breaks(name, &full_data(name), 853, grapheme::boundaries);
}
#[test]
#[ignore = "hourly: requires the pinned Unicode files in EXACT_UCD_DIR"]
fn unicode_full_line_break() {
    let name = "LineBreakTest";
    breaks(name, &full_data(name), 19_346, linebreak::boundaries);
}
#[test]
#[ignore = "hourly: requires the pinned Unicode files in EXACT_UCD_DIR"]
fn unicode_full_bidi_classes() {
    check_bidi_classes(&full_data("BidiTest"), (490_846, 770_241));
}
#[test]
#[ignore = "hourly: requires the pinned Unicode files in EXACT_UCD_DIR"]
fn unicode_full_bidi_characters() {
    check_bidi_characters(&full_data("BidiCharacterTest"), 91_707);
}
#[test]
fn harness_rejects_seeded_rule_failures() {
    assert!(!segmentation("÷ 0061 × 0301 ÷", |s| s
        .char_indices()
        .map(|p| p.0)
        .chain([s.len()])
        .collect()));
    assert!(!segmentation("× 000D × 000A ÷", |s| vec![1, s.len()]));
    let mut p = bidi::resolve("א1", Some(0));
    p.levels[1] = Some(1);
    assert!(!results_match(&p, &[Some(1), Some(2)], &[1, 0]));
    let mut p = bidi::resolve("א(א)", Some(0));
    // Leave the closing bracket neutral at the base level.
    p.levels[3] = Some(0);
    assert!(!results_match(&p, &[Some(1); 4], &[3, 2, 1, 0]));
}

#[test]
fn bracket_stack_overflow_discards_preceding_pairs() {
    use exact_text_tables::BidiClass::{L, R};
    for (openers, close) in [(63, R), (64, L)] {
        let text = format!("א(ב)a{}a", "(".repeat(openers));
        let p = bidi::resolve(&text, Some(0));
        assert_eq!(p.classes[3], close, "{openers} unfinished openers");
    }
}
