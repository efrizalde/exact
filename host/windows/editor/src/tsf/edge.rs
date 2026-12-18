use exact_text_tables::{
    bidi_class, grapheme_break_class, is_extended_pictographic, script,
    BidiClass::*,
    GraphemeBreakClass,
    Script::{Arabic, Cyrillic, Greek, Han, Hebrew, Hiragana, Katakana, Latin},
};

// Nonspacing marks inherit the direction of the letter (UAX #9 W1).
pub(super) fn letter_rtl(mut chars: impl Iterator<Item = char>) -> Option<bool> {
    let c = chars.next()?;
    if !c.is_alphabetic() || grapheme_break_class(c) != GraphemeBreakClass::Other {
        return None;
    }
    match (bidi_class(c), script(c)) {
        (L, Latin | Greek | Cyrillic | Han | Hiragana | Katakana) => {
            chars.all(|mark| bidi_class(mark) == NSM).then_some(false)
        }
        // Keep RTL marks to the pairs checked in both directions in LLP 1197 D2.
        (R | AL, Hebrew | Arabic) => match (c, chars.next()) {
            (_, None) => Some(true),
            ('\u{5d0}'..='\u{5ea}', Some('\u{5b0}'..='\u{5bc}'))
            | ('\u{621}'..='\u{63a}' | '\u{641}'..='\u{64a}', Some('\u{64b}'..='\u{652}')) => {
                chars.next().is_none().then_some(true)
            }
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn base_letter(c: char) -> bool {
    letter_rtl(std::iter::once(c)) == Some(false)
}

// At either end of a level-zero paragraph, a neutral picture or space
// resolves to L even next to an RTL run (UAX #9 N1, N2).
pub(super) fn outer_grapheme(mut chars: impl Iterator<Item = char>) -> bool {
    let Some(base) = chars.next() else {
        return false;
    };
    let regional = |c| grapheme_break_class(c) == GraphemeBreakClass::RegionalIndicator;
    let picture = |c| is_extended_pictographic(c) && bidi_class(c) == ON;
    if base == ' ' {
        chars.next().is_none()
    } else if regional(base) {
        chars.all(regional)
    } else if picture(base) {
        chars
            .all(|c| matches!(c, '\u{fe0f}' | '\u{200d}' | '\u{1f3fb}'..='\u{1f3ff}') || picture(c))
    } else {
        letter_rtl(std::iter::once(base).chain(chars)) == Some(false)
    }
}

// UAX #9 W7 resolves digits between LTR letters or field edges to L.
// A bracket paired outside that interval encloses a bounding L (N0).
// A pair inside cannot enclose an R. Remaining neutrals resolve to L (N1).
pub(super) fn rtl(
    mut outward: impl Iterator<Item = char>,
    units: usize,
    multiline: bool,
) -> Option<bool> {
    // Check the adjacent grapheme and look past at most 64 simple
    // characters on this side for a strong letter or the field edge.
    for distance in 0..=64 {
        let Some(c) = outward.next() else {
            return Some(false);
        };
        let punctuation = matches!(c, '、' | '。' | '「' | '」' | '『' | '』' | '！' | '？');
        let simple = c.is_ascii_graphic() || punctuation;
        if distance == 0
            && (units != c.len_utf16()
                || (multiline && (units != 1 || !(simple || base_letter(c))))
                || grapheme_break_class(c) != GraphemeBreakClass::Other)
        {
            return None;
        }
        if c.is_alphabetic() {
            return match bidi_class(c) {
                L => Some(false),
                R | AL if distance == 0 => Some(true),
                _ => None,
            };
        }
        if !simple && c != ' ' {
            return None;
        }
    }
    None
}
