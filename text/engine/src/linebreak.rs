//! UAX #14. One token represents a base and its LB9 suffix.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_text_tables::{
    east_asian_width, is_extended_pictographic, is_mn_or_mc, is_pi_or_pf, is_unassigned_cn,
    line_break_class, EastAsianWidth as Width, LineBreakClass as C,
};
use C::*;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Token {
    class: C,
    ch: char,
    zwj_end: bool,
}
pub(super) const ASCII_LINE_BREAK: [C; 128] = [
    CM, CM, CM, CM, CM, CM, CM, CM, CM, BA, LF, BK, BK, CR, CM, CM, // 0x00..=0x0F
    CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, CM, // 0x10..=0x1F
    SP, EX, QU, AL, PR, PO, AL, QU, OP, CP, AL, PR, IS, HY, IS, SY, // 0x20..=0x2F
    NU, NU, NU, NU, NU, NU, NU, NU, NU, NU, IS, IS, AL, AL, AL, EX, // 0x30..=0x3F
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, // 0x40..=0x4F
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, OP, PR, CP, AL, AL, // 0x50..=0x5F
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, // 0x60..=0x6F
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, OP, BA, CL, AL, CM, // 0x70..=0x7F
];

impl Token {
    #[inline]
    fn east(self) -> bool {
        !self.ch.is_ascii() && matches!(east_asian_width(self.ch), Width::W | Width::F | Width::H)
    }
    #[inline]
    fn initial_quote(self) -> bool {
        !self.ch.is_ascii()
            && is_pi_or_pf(self.ch)
            && matches!(
                self.ch,
                '«' | '‘'
                    | '‛'
                    | '“'
                    | '‟'
                    | '‹'
                    | '\u{2e02}'
                    | '\u{2e04}'
                    | '\u{2e09}'
                    | '\u{2e0c}'
                    | '\u{2e1c}'
                    | '\u{2e20}'
            )
    }
    #[inline]
    fn final_quote(self) -> bool {
        !self.ch.is_ascii() && is_pi_or_pf(self.ch) && !self.initial_quote()
    }
    #[inline]
    fn aksara(self) -> bool {
        matches!(self.class, AK | AS) || self.ch == '◌'
    }
}
pub fn mandatory(c: C) -> bool {
    matches!(c, BK | CR | LF | NL)
}
fn raw_class(ch: char) -> C {
    ASCII_LINE_BREAK
        .get(ch as usize)
        .copied()
        .unwrap_or_else(|| line_break_class(ch))
}
fn push_token(
    out_last: Option<&mut (usize, Token)>,
    offset: usize,
    mut ch: char,
    strict: &impl Fn(usize) -> bool,
) -> Option<(usize, Token)> {
    let raw = raw_class(ch);
    let class = match raw {
        AI | SG | XX => AL,
        SA if is_mn_or_mc(ch) => CM,
        SA => AL,
        CJ if strict(offset) => NS,
        CJ => ID,
        c => c,
    };
    if matches!(class, CM | ZWJ) {
        if let Some((_, prev)) = out_last {
            if !mandatory(prev.class) && !matches!(prev.class, SP | ZW) {
                prev.zwj_end = raw == ZWJ;
                return None;
            }
        }
        ch = 'A';
    }
    Some((
        offset,
        Token {
            class: if matches!(class, CM | ZWJ) { AL } else { class },
            ch,
            zwj_end: raw == ZWJ,
        },
    ))
}
async fn tokens(
    text: &str,
    strict: impl Fn(usize) -> bool,
    work: &mut crate::work::Work,
) -> Vec<(usize, Token)> {
    if !work.can_wait_for_shaping {
        let mut out: Vec<(usize, Token)> = Vec::with_capacity(text.len());
        for (offset, ch) in text.char_indices() {
            if let Some(tok) = push_token(out.last_mut(), offset, ch, &strict) {
                out.push(tok);
            }
        }
        return out;
    }
    let mut out = crate::work::Parts::<(usize, Token)>::default();
    for (offset, ch) in text.char_indices() {
        charge!(work);
        if let Some(tok) = push_token(out.last_mut(), offset, ch, &strict) {
            out.push(tok);
        }
    }
    out.gather(work).await
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BreakState {
    last: Option<Token>,
    before: Option<Token>,
    non_space: Option<C>,
    initial_quote_after_prefix: bool,
    numeric: bool,
    numeric_close: bool,
    ri_odd: bool,
}
impl BreakState {
    fn push(&mut self, t: Token) {
        let c = t.class;
        if c != SP {
            self.initial_quote_after_prefix = t.initial_quote()
                && self.last.is_none_or(|p| {
                    mandatory(p.class) || matches!(p.class, OP | QU | GL | SP | ZW)
                });
            self.non_space = Some(c);
        }
        self.numeric_close = matches!(c, CL | CP) && self.numeric;
        self.numeric = c == NU || (self.numeric && matches!(c, SY | IS));
        self.ri_odd = c == RI && !self.ri_odd;
        self.before = self.last;
        self.last = Some(t);
    }
    fn allows(self, right: Token, next: Option<Token>, after_next: Option<Token>) -> bool {
        let Some(left) = self.last else { return false };
        let (a, b) = (left.class, right.class);
        let prev = self.before.map(|t| t.class);
        let n = next.map(|t| t.class);
        if a == CR && b == LF {
            return false;
        }
        if mandatory(a) {
            return true;
        }
        if mandatory(b) || matches!(b, SP | ZW) {
            return false;
        }
        if self.non_space == Some(ZW) {
            return true;
        }
        if left.zwj_end || a == WJ || b == WJ || a == GL || (b == GL && !matches!(a, SP | HY | HH))
        {
            return false;
        }
        if matches!(b, CL | CP | EX | SY)
            || self.non_space == Some(OP)
            || self.initial_quote_after_prefix
        {
            return false;
        }
        if b == QU
            && right.final_quote()
            && n.is_none_or(|c| {
                mandatory(c) || matches!(c, SP | GL | WJ | CL | QU | CP | EX | IS | SY | ZW)
            })
        {
            return false;
        }
        if a == SP && b == IS && n == Some(NU) {
            return true;
        }
        if b == IS
            || (matches!(self.non_space, Some(CL | CP)) && b == NS)
            || (self.non_space == Some(B2) && b == B2)
        {
            return false;
        }
        if a == SP {
            return true;
        }
        if b == QU && (!right.initial_quote() || !left.east() || !next.is_some_and(Token::east)) {
            return false;
        }
        if a == QU
            && (!left.final_quote() || !right.east() || !self.before.is_some_and(Token::east))
        {
            return false;
        }
        if matches!(a, CB) || matches!(b, CB) {
            return true;
        }
        if matches!(a, HY | HH)
            && matches!(b, AL | HL)
            && prev.is_none_or(|p| mandatory(p) || matches!(p, SP | ZW | CB | GL))
        {
            return false;
        }
        if matches!(b, BA | HH | HY | NS | IN)
            || a == BB
            || (prev == Some(HL) && matches!(a, HY | HH) && b != HL)
            || (a == SY && b == HL)
        {
            return false;
        }
        if matches!(
            (a, b),
            (AL | HL, NU)
                | (NU, AL | HL)
                | (PR, ID | EB | EM)
                | (ID | EB | EM, PO)
                | (PR | PO, AL | HL)
                | (AL | HL, PR | PO)
        ) {
            return false;
        }
        if (self.numeric || self.numeric_close) && matches!(b, PO | PR)
            || self.numeric && b == NU
            || matches!(a, HY | IS | PO | PR) && b == NU
        {
            return false;
        }
        if matches!(a, PO | PR)
            && b == OP
            && (n == Some(NU) || n == Some(IS) && after_next.is_some_and(|t| t.class == NU))
        {
            return false;
        }
        if matches!(
            (a, b),
            (JL, JL | JV | H2 | H3)
                | (JV | H2, JV | JT)
                | (JT | H3, JT)
                | (JL | JV | JT | H2 | H3, PO)
                | (PR, JL | JV | JT | H2 | H3)
                | (AL | HL, AL | HL)
        ) {
            return false;
        }
        if (a == AP && right.aksara())
            || (left.aksara() && matches!(b, VF | VI))
            || (a == VI && self.before.is_some_and(Token::aksara) && (b == AK || right.ch == '◌'))
            || (left.aksara() && right.aksara() && n == Some(VF))
        {
            return false;
        }
        if matches!((a, b), (IS, AL | HL))
            || (matches!(a, AL | HL | NU) && b == OP && !right.east())
            || (a == CP && !left.east() && matches!(b, AL | HL | NU))
            || (self.ri_odd && b == RI)
        {
            return false;
        }
        !(b == EM && (a == EB || is_unassigned_cn(left.ch) && is_extended_pictographic(left.ch)))
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Opportunity {
    pub byte: usize,
    pub forced: bool,
    pub after_lookahead: BreakState,
    pub state: BreakState,
}
/// Resume before the token at the checkpoint. Offsets in the result are relative to the suffix.
pub fn opportunities(text: &str, mut state: BreakState) -> Vec<Opportunity> {
    let tokens = crate::work::finish(tokens(text, |_| true, &mut Default::default()));
    let mut out = vec![];
    for (i, &(byte, t)) in tokens.iter().enumerate() {
        if state.allows(
            t,
            tokens.get(i + 1).map(|p| p.1),
            tokens.get(i + 2).map(|p| p.1),
        ) {
            let mut after_lookahead = state;
            after_lookahead.push(t);
            out.push(Opportunity {
                after_lookahead,
                byte,
                forced: state.last.is_some_and(|v| mandatory(v.class)),
                state,
            });
        }
        state.push(t);
    }
    out.push(Opportunity {
        byte: text.len(),
        after_lookahead: state,
        forced: state.last.is_some_and(|v| mandatory(v.class)),
        state,
    });
    out
}
pub fn boundaries(text: &str) -> Vec<usize> {
    opportunities(text, BreakState::default())
        .into_iter()
        .map(|p| p.byte)
        .collect()
}

mod css;
pub use css::*;

#[cfg(test)]
mod ascii_tests {
    use super::*;

    #[test]
    fn ascii_line_break_table_matches_unicode_table() {
        for b in 0u8..128 {
            let ch = b as char;
            assert_eq!(
                ASCII_LINE_BREAK[b as usize],
                line_break_class(ch),
                "byte {b:#x}"
            );
            assert!(
                !matches!(east_asian_width(ch), Width::W | Width::F | Width::H),
                "eaw byte {b:#x}"
            );
            assert!(!is_pi_or_pf(ch), "pi/pf byte {b:#x}");
        }
    }
}
