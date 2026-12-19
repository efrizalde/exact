use super::*;

/// Expected values from `bun -e`: `s.indexOf(t)`, and `s.split(sep)`
/// with each piece `.toWellFormed()`.
#[test]
fn index_of_and_split_are_javascripts() {
    for (s, t, want) in [
        ("hello", "l", 2.0),
        ("hello", "", 0.0),
        ("", "", 0.0),
        ("hello", "z", -1.0),
        ("a😀b", "b", 3.0),
        ("😀😀", "😀", 0.0),
        ("é😀é", "é", 0.0),
        ("x😀é", "é", 3.0),
    ] {
        assert_eq!(index_of(s, t), want, "{s:?}.indexOf({t:?})");
    }
    for (s, sep, want) in [
        ("a,b,,c", ",", vec!["a", "b", "", "c"]),
        ("", ",", vec![""]),
        ("", "", vec![]),
        ("abc", "", vec!["a", "b", "c"]),
        ("a😀", "", vec!["a", "\u{FFFD}", "\u{FFFD}"]),
        ("aaa", "aa", vec!["", "a"]),
        (",a,", ",", vec!["", "a", ""]),
        ("a😀b😀", "😀", vec!["a", "b", ""]),
    ] {
        assert_eq!(split(s, sep), want, "{s:?}.split({sep:?})");
        assert_eq!(pieces(s, sep), want.len(), "{s:?}.split({sep:?}).length");
    }
}

/// Expected values from `bun -e`, `….toWellFormed()`.
#[test]
fn slice_is_javascripts_over_code_units() {
    let inf = f64::INFINITY;
    for (s, a, b, want) in [
        ("hello", 1.0, 3.0, "el"),
        ("hello", -3.0, inf, "llo"),
        ("hello", 1.9, -1.2, "ell"),
        ("hello", f64::NAN, 2.0, "he"),
        ("hello", -inf, inf, "hello"),
        ("hello", inf, 2.0, ""),
        ("hello", 3.0, 1.0, ""),
        ("a😀b", 1.0, 2.0, "\u{FFFD}"),
        ("a😀b", 2.0, 4.0, "\u{FFFD}b"),
        ("a😀b", 0.0, -1.0, "a😀"),
        ("ab", -0.0, 1.0, "a"),
        ("calc", 0.0, -1.0, "cal"),
        ("", 0.0, inf, ""),
    ] {
        assert_eq!(slice(s, a, b), want, "{s:?}.slice({a}, {b})");
    }
}

#[test]
fn transfer_html_checks_the_escaped_utf8_length() {
    assert_eq!(escape_html("峰", 3), Ok(None));
    assert_eq!(escape_html("峰", 2), Err(TooLong));
    assert_eq!(escape_html("峰&😀", 12), Ok(Some("峰&amp;😀".into())));
    assert_eq!(escape_html("峰&😀", 11), Err(TooLong));
    assert_eq!(escape_html("峰&😀", 7), Err(TooLong));
    assert_eq!(escape_html("&&", 9), Err(TooLong));
}

#[test]
fn replace_all_is_javascripts_with_get_substitution() {
    for (s, find, with, want) in [
        ("aXbXc", "X", "-", "a-b-c"),
        ("aaa", "aa", "b", "ba"),
        ("abc", "", "-", "-a-b-c-"),
        ("😀", "", "", "😀"),
        ("😀", "", "-", "-\u{FFFD}-\u{FFFD}-"),
        ("😀😀", "", "", "😀😀"),
        (
            "abc",
            "b",
            "[$&|$`|$'|$$|$1|$<n>|$]",
            "a[b|a|c|$|$1|$<n>|$]c",
        ),
        ("abc", "", "$`", "aababcabc"),
        ("x.y", ".", "$$", "x$y"),
        ("-5", "-", "", "5"),
        ("abc", "d", "x", "abc"),
        ("", "", " ", " "),
    ] {
        assert_eq!(
            replace_all(s, find, with, usize::MAX).as_deref(),
            Ok(want),
            "{s:?}.replaceAll({find:?}, {with:?})"
        );
    }
}

/// The bound is the normalized result's UTF-8 length, exactly: a pair
/// an empty pattern split and rejoined counts 4, a lone half 3.
#[test]
fn replace_all_counts_split_pairs_at_the_byte_boundary() {
    assert_eq!(replace_all("😀😀", "", "", 8).as_deref(), Ok("😀😀"));
    assert_eq!(replace_all("😀😀", "", "", 7), Err(TooLong));
    // A result that ends on a completed pair past the limit (the JS
    // target's budget.js holds the same).
    assert_eq!(replace_all("xxx", "x", "😀", 8), Err(TooLong));
    assert_eq!(replace_all("xx", "x", "😀", 8).as_deref(), Ok("😀😀"));
    let many = "😀".repeat(100);
    assert_eq!(
        replace_all(&many, "", "", 400).as_deref(),
        Ok(many.as_str())
    );
    assert_eq!(replace_all(&many, "", "", 399), Err(TooLong));
    // Each half alone, then a hyphen: 3 + 1 per half, 1 more at the start.
    assert_eq!(replace_all("😀", "", "-", 9).map(|s| s.len()), Ok(9));
    assert_eq!(replace_all("😀", "", "-", 8), Err(TooLong));
    // The halves `` $` `` carries across pieces: h, h, l, h, l is a lone
    // half and two pairs, 3 + 4 + 4.
    assert_eq!(
        replace_all("😀", "", "$`", 11).as_deref(),
        Ok("\u{FFFD}😀😀")
    );
    assert_eq!(replace_all("😀", "", "$`", 10), Err(TooLong));
    // A slice's half cut at the end is settled there, 3 bytes.
    assert_eq!(slice("😀", 0.0, 1.0).len(), 3);
}

/// `` $` `` doubles the string at every boundary: the result is
/// quadratic, and the bound stops it before it is built.
#[test]
fn a_quadratic_substitution_traps_at_the_bound() {
    let s = "x".repeat(10_000);
    assert_eq!(replace_all(&s, "", "$`$'", 1 << 20), Err(TooLong));
}

/// Order across U+E000 and U+10000, where code-point order differs.
#[test]
fn order_is_code_unit_order() {
    assert_eq!(order("09:30", "10:00"), Ordering::Less);
    assert_eq!(order("\u{E000}", "\u{10000}"), Ordering::Greater);
    assert!("\u{E000}" < "\u{10000}", "Rust's own order differs");
    assert_eq!(order("a", "ab"), Ordering::Less);
    assert_eq!(order("b", "ab"), Ordering::Greater);
    assert_eq!(order("", "a"), Ordering::Less);
    assert_eq!(order("é", "é"), Ordering::Equal);
}
