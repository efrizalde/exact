#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_text_tables::{
    grapheme_break_class, indic_conjunct_break, is_extended_pictographic, GraphemeBreakClass as G,
    IndicConjunctBreak as I,
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct GraphemeState {
    previous: Option<G>,
    ri_odd: bool,
    linker: bool,
    pictographic: bool,
    pictographic_zwj: bool,
}
impl GraphemeState {
    /// Consumes one scalar and reports a boundary immediately before it.
    #[inline]
    pub fn advance(&mut self, ch: char) -> bool {
        use G::*;
        if matches!(ch, ' '..='~') {
            let split = self.previous != Some(Prepend);
            self.ri_odd = false;
            self.linker = false;
            self.pictographic_zwj = false;
            self.pictographic = false;
            self.previous = Some(Other);
            return split;
        }
        let current = grapheme_break_class(ch);
        let indic = indic_conjunct_break(ch);
        let pict = is_extended_pictographic(ch);
        let split = match (self.previous, current) {
            (None, _) => true,
            (Some(CR), LF) => false,
            (Some(Control | CR | LF), _) | (_, Control | CR | LF) => true,
            (Some(L), L | V | LV | LVT) | (Some(LV | V), V | T) | (Some(LVT | T), T) => false,
            (_, Extend | ZWJ | SpacingMark) | (Some(Prepend), _) => false,
            _ if self.linker && indic == I::Consonant => false,
            _ if self.pictographic_zwj && pict => false,
            (Some(RegionalIndicator), RegionalIndicator) => !self.ri_odd,
            _ => true,
        };
        self.ri_odd = current == RegionalIndicator && !self.ri_odd;
        self.linker = indic == I::Linker || (indic == I::Extend && self.linker);
        self.pictographic_zwj = self.pictographic && current == ZWJ;
        self.pictographic = pict || (current == Extend && self.pictographic);
        self.previous = Some(current);
        split
    }
}

/// Number of preceding scalars to replay from a known grapheme boundary.
/// Supply characters in reverse order, stopping at the start of the text
/// or another known boundary. A nonempty prefix always replays at least one.
pub fn restart_distance(mut before: impl Iterator<Item = char>) -> usize {
    let Some(mut right) = before.next() else {
        return 0;
    };
    let mut distance = 1;
    for left in before {
        // Assume every possible join across the pair. A preceding linker
        // or pictograph may still apply. A regional indicator on the
        // left may be the first of a pair. The other rules need only left.
        let mut state = GraphemeState {
            linker: true,
            pictographic: true,
            ..Default::default()
        };
        state.advance(left);
        if state.advance(right) {
            break;
        }
        right = left;
        distance += 1;
    }
    distance
}

pub fn boundaries(text: &str) -> Vec<usize> {
    crate::work::finish(boundary_steps(text, 0, &mut Default::default()))
}
/// The boundaries of `text`, which has `scalars` characters or fewer: the list takes its
/// room once, so a boundary written moves none before it.
pub(crate) async fn boundary_steps(
    text: &str,
    scalars: usize,
    work: &mut crate::work::Work,
) -> Vec<usize> {
    let bytes = text.as_bytes();
    if bytes.is_ascii() {
        let mut bounds = Vec::with_capacity(bytes.len() + 1);
        for (n, chunk) in bytes.chunks(256).enumerate() {
            if work.due_chunk(chunk.len()) {
                crate::work::checkpoint().await;
            }
            // CRLF is the only ASCII pair without a boundary, even across chunks.
            let mut next = n * 256;
            let end = next + chunk.len();
            let from = next.saturating_sub(1);
            for (offset, _) in text[from..end].match_indices('\r') {
                let lf = from + offset + 1;
                if lf < end && bytes[lf] == b'\n' {
                    bounds.extend(next..lf);
                    next = lf + 1;
                }
            }
            bounds.extend(next..end);
        }
        bounds.push(bytes.len());
        return bounds;
    }
    let mut state = GraphemeState::default();
    let mut bounds = Vec::with_capacity(scalars + 1);
    for (i, c) in text.char_indices() {
        charge!(work);
        if state.advance(c) {
            bounds.push(i);
        }
    }
    bounds.push(text.len());
    bounds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_controls_across_chunks() {
        let text = "x".repeat(255) + "\r\n\r\t\n\r\n";
        let expected: Vec<_> = (0..=text.len()).filter(|&i| i != 256 && i != 261).collect();
        assert_eq!(boundaries(&text), expected);
    }

    #[test]
    fn printable_ascii_matches_unicode_grapheme_tables() {
        for b in 0x20u8..=0x7E {
            let ch = b as char;
            assert_eq!(grapheme_break_class(ch), G::Other, "byte {b:#x}");
            assert_eq!(indic_conjunct_break(ch), I::None, "byte {b:#x}");
            assert!(!is_extended_pictographic(ch), "byte {b:#x}");
        }
    }
}
