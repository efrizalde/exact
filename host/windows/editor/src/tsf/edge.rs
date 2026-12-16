use exact_text_tables::{
    bidi_class, grapheme_break_class, script, BidiClass::*, GraphemeBreakClass, Script,
};

fn visible_letter(c: char) -> bool {
    c.is_alphabetic()
        && matches!(
            script(c),
            Script::Latin
                | Script::Greek
                | Script::Cyrillic
                | Script::Han
                | Script::Hiragana
                | Script::Katakana
        )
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
                || (multiline && (units != 1 || !(simple || visible_letter(c))))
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
