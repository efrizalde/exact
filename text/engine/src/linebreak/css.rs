use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{
    grapheme,
    items::Flow,
    whitespace::{self, wraps},
};
use exact_layout::{
    Lang, LineBreak, OverflowWrap, Segmentation, Shaper, TextStyle, WhiteSpace, WordBreak,
};
#[derive(Clone, Copy, Debug, Default)]
pub struct CssLineBreakConfig {
    pub white_space: WhiteSpace,
    pub line_break: LineBreak,
    pub word_break: WordBreak,
    pub overflow_wrap: OverflowWrap,
    pub lang: Lang,
}
impl CssLineBreakConfig {
    pub(crate) fn emergency(self) -> bool {
        wraps(self.white_space)
            && (self.word_break == WordBreak::BreakWord
                || self.overflow_wrap != OverflowWrap::Normal)
    }
}
impl From<&TextStyle> for CssLineBreakConfig {
    fn from(s: &TextStyle) -> Self {
        Self {
            white_space: if s.text_wrap == exact_layout::TextWrap::Nowrap {
                WhiteSpace::Nowrap
            } else {
                s.white_space
            },
            line_break: s.line_break,
            word_break: s.word_break,
            overflow_wrap: s.overflow_wrap,
            lang: s.lang,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BreakKind {
    Soft,
    Forced,
    Emergency,
    End,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CssBreak {
    pub byte: usize,
    pub kind: BreakKind,
    pub after_lookahead: BreakState,
    pub state: BreakState,
}
pub fn css_breaks(
    text: &str,
    config: CssLineBreakConfig,
    shaper: &mut dyn Shaper,
) -> Vec<CssBreak> {
    let words = if text.chars().any(|c| line_break_class(c) == SA) {
        shaper.word_boundaries(text, config.lang)
    } else {
        None
    };
    tailored(text, config, words.as_ref().map_or(&[], |w| &w.boundaries))
}
pub(crate) async fn for_flow(
    (flow, clusters): (&Flow, &[usize]),
    styles: &[TextStyle],
    shaper: &mut dyn Shaper,
    state: BreakState,
    [places, end_stays, newline, break_spaces, separated]: [bool; 5],
    work: &mut crate::work::Work,
    emit: &mut dyn FnMut(CssBreak),
) -> Vec<Segmentation> {
    if !flow.has_paint_positions {
        return breaks_in_flow(flow, styles, shaper, clusters, state, work, emit).await;
    }

    let BreakInput {
        visible,
        original,
        hanging,
        ..
    } = project_break_input(flow, styles, newline, work).await;
    let clusters = grapheme::boundary_steps(&visible.text, visible.cells.len(), work).await;
    // Restore the original offsets before publishing any projected breaks.
    let mut found = crate::work::Parts::default();
    let mut words = breaks_in_flow(&visible, styles, shaper, &clusters, state, work, &mut |b| {
        found.push(b)
    })
    .await;
    let map = |byte| original[visible.index(byte)];
    let hanging = if places { &hanging[..] } else { &[] };
    let mut breaks = restore_breaks(
        found.gather(work).await,
        &visible,
        &original,
        flow,
        styles,
        hanging,
        [places, end_stays, break_spaces, separated],
        work,
    )
    .await
    .breaks;
    for segmentation in &mut words {
        charge!(work);
        for byte in &mut segmentation.boundaries {
            charge!(work);
            *byte = map(*byte);
        }
    }
    if breaks.last().is_none_or(|b| b.byte < flow.text.len()) {
        let state = breaks.last().map_or(state, |b| b.after_lookahead);
        breaks.push(CssBreak {
            byte: flow.text.len(),
            kind: BreakKind::End,
            after_lookahead: state,
            state,
        });
    }
    for b in breaks {
        charge!(work);
        emit(b);
    }
    words
}

/// The breaks of the projected text at their bytes in the flow.
struct Restored {
    breaks: Vec<CssBreak>,
    /// Left-out cells read to find the places among them.
    #[cfg(test)]
    cells_read: usize,
}

/// Each break of the projected text takes its byte in `flow`. The cells
/// left out before a break are read once, to find the places among them.
/// `hanging` holds the bytes of the places that follow a hanging space
/// inside a run of them, in order: each is a wrap opportunity of its own.
#[inline(always)]
async fn restore_breaks(
    found: Vec<CssBreak>,
    visible: &Flow,
    original: &[usize],
    flow: &Flow,
    styles: &[TextStyle],
    hanging: &[usize],
    [both, end_stays, break_spaces, separated]: [bool; 4],
    work: &mut crate::work::Work,
) -> Restored {
    let mut restored = Restored {
        breaks: Vec::with_capacity(found.len() + 1 + hanging.len()),
        #[cfg(test)]
        cells_read: 0,
    };
    let mut hanging = hanging.iter().copied().peekable();
    let mut visited = 0;
    let mut follows_text = false;
    for mut b in found {
        charge!(work);
        let at = visible.index(b.byte);
        for (cell, &byte) in visible.cells[visited..at]
            .iter()
            .zip(&original[visited..at])
        {
            charge!(work);
            if cell.is_forced_break() {
                follows_text = false;
            } else if cell.ch() != ' '
                || break_spaces
                    && !follows_text
                    && flow.opening_decorations_at(byte).any(|decorated| decorated)
            {
                follows_text = true;
            }
        }
        visited = at;
        // Where the cells left out before this break begin: the end of the
        // visible cell before it.
        let before = match at.checked_sub(1) {
            Some(previous) => original[previous] + visible.cells[previous].ch().len_utf8(),
            None => 0,
        };
        let mut both_sides = None;
        if b.kind == BreakKind::Forced {
            b.byte = before;
        } else {
            b.byte = original[at];
            // A wrap opportunity the text has where out-of-flow places stand
            // lies on both sides of them: the places stay on the line when
            // the line fits with all before them, and start the next
            // otherwise. The places that end a paragraph stand at such an
            // opportunity where the text before them wraps: they leave a
            // last line that does not fit.
            let places = flow.cells.get(flow.index(before)..flow.index(b.byte));
            #[cfg(test)]
            {
                restored.cells_read += places.map_or(0, <[_]>::len);
            }
            let wraps = |previous: usize| {
                b.kind != BreakKind::End
                    || whitespace::wraps(styles[visible.style(previous)].white_space)
            };
            // An empty inline box before a place holds the opportunity
            // after itself: the place after it starts the next line.
            let (mut place, mut empty, mut after_empty) = (false, false, None);
            let mut split_group = false;
            for c in places.unwrap_or_default() {
                charge!(work);
                if !c.is_place() {
                    empty = true;
                } else if empty
                    && after_empty.is_none()
                    && (!place || separated && b.kind == BreakKind::Soft)
                {
                    after_empty = Some(c.byte());
                    split_group = place;
                }
                place |= c.is_place();
            }
            if both && at.checked_sub(1).is_some_and(wraps) && place {
                let kind = match b.kind {
                    BreakKind::End => BreakKind::Soft,
                    kind => kind,
                };
                // The paragraph's last break stays its end: the opportunity
                // after the empty inline is a break of its own before it.
                // A place that starts an inline wraps with the following
                // separator unless that separator resumes the outer text.
                let between_spaces = break_spaces
                    && follows_text
                    && after_empty.is_none_or(|byte| {
                        !flow.opens_inline_at(byte) || flow.resumes_outer_text_at(b.byte)
                    })
                    && visible.cells.get(at).is_some_and(|cell| cell.ch() == ' ')
                    && visible.cells[at - 1].ch() == ' '
                    && styles[visible.style(at - 1)].white_space == WhiteSpace::BreakSpaces;
                match after_empty {
                    Some(byte) if (b.kind == BreakKind::Soft || !end_stays) && !between_spaces => {
                        if split_group {
                            both_sides = Some(CssBreak { byte: before, ..b });
                        }
                        b.byte = byte;
                    }
                    after_empty => {
                        both_sides = Some(CssBreak {
                            byte: after_empty
                                .filter(|_| kind == BreakKind::Soft && !split_group)
                                .unwrap_or(before),
                            kind,
                            ..b
                        })
                    }
                }
            }
        }
        let next = both_sides.map_or(b.byte, |b| b.byte);
        while let Some(byte) = hanging.next_if(|&byte| byte <= next) {
            charge!(work);
            if byte < next {
                restored.breaks.push(CssBreak {
                    byte,
                    kind: BreakKind::Soft,
                    ..b
                });
            }
        }
        restored.breaks.extend(both_sides);
        restored.breaks.push(b);
    }
    restored
}

struct BreakInput {
    visible: Flow,
    original: Vec<usize>,
    /// The byte of each place that follows a hanging space with white
    /// space after it: the line may end before the place, the space
    /// hanging, though the spaces around it have no opportunity between
    /// them (CSS Text 3 §4.1.3).
    hanging: Vec<usize>,
    #[cfg(test)]
    cells_visited: usize,
}

async fn project_break_input(
    flow: &Flow,
    styles: &[TextStyle],
    newline: bool,
    work: &mut crate::work::Work,
) -> BreakInput {
    // Empty inline boxes and out-of-flow places need a paint position and
    // occupy no character in line breaking. Keep the original byte for each
    // retained scalar.
    let mut input = BreakInput {
        visible: Flow::with_capacity(flow.text.len(), flow.cells.len()),
        original: Vec::with_capacity(flow.cells.len() + 1),
        hanging: Vec::new(),
        #[cfg(test)]
        cells_visited: 0,
    };
    let space = |cell: &crate::items::Cell| matches!(cell.ch(), ' ' | '\t');
    // The first place since the last retained cell.
    let mut place = None;
    for (ci, cell) in flow.cells.iter().enumerate() {
        charge!(work);
        #[cfg(test)]
        {
            input.cells_visited += 1;
        }
        if !cell.is_outside_line_breaking() {
            if let (Some(byte), Some(previous)) = (place.take(), input.visible.cells.last()) {
                let prev_style = input.visible.style(input.visible.cells.len() - 1);
                if space(previous)
                    && (space(cell) && styles[prev_style].white_space == WhiteSpace::PreWrap
                        || newline
                            && cell.is_forced_break()
                            && matches!(
                                styles[prev_style].white_space,
                                WhiteSpace::PreWrap | WhiteSpace::BreakSpaces
                            ))
                {
                    input.hanging.push(byte);
                }
            }
            input.visible.push_copied_cell(flow, ci);
            input.original.push(cell.byte());
        } else if cell.is_place() && place.is_none() {
            place = Some(cell.byte());
        }
    }
    input.visible.finish_indices();
    input.original.push(flow.text.len());
    input
}

#[cfg(test)]
#[test]
fn projecting_break_input_visits_each_cell_once() {
    use crate::items::ItemKind;
    use std::time::Instant;

    for cells in [64, 512] {
        let mut flow = Flow::default();
        for index in 0..cells {
            let empty = index % 2 == 1;
            flow.push_raw(
                if empty { '\u{2060}' } else { 'a' },
                index..index + 1,
                0,
                if empty {
                    ItemKind::EmptyInline { decorated: false }
                } else {
                    ItemKind::Text
                },
            );
        }
        flow.finish_indices();
        for seed in [false, true] {
            let start = Instant::now();
            let input = crate::work::finish(project_break_input(
                &flow,
                &[TextStyle::default()],
                true,
                &mut Default::default(),
            ));
            let repeated = if seed {
                crate::work::finish(project_break_input(
                    &flow,
                    &[TextStyle::default()],
                    true,
                    &mut Default::default(),
                ))
                .cells_visited
            } else {
                0
            };
            let visits = input.cells_visited + repeated;
            println!(
                "{cells} cells, seed {seed}, {visits} visits in {:?}",
                start.elapsed()
            );
            assert_eq!(input.visible.text.len(), cells / 2);
            assert_eq!(visits <= cells, !seed);
        }
    }
}

/// The cost of restoring breaks: over a flow of `n` cells with a wrap
/// opportunity at every fourth and two places standing in it, the cells
/// read to find places are at most the `n / 2` cells left out, at two
/// sizes eightfold apart. Seeded: the breaks restored twice.
#[cfg(test)]
#[test]
fn restoring_breaks_reads_each_left_out_cell_once() {
    use crate::items::ItemKind;
    use exact_layout::{LayoutUnit, NodeKey, VerticalAlign};

    for cells in [64, 512] {
        let mut flow = Flow::default();
        for index in 0..cells {
            let (ch, kind) = match index % 4 {
                0 => ('a', ItemKind::Text),
                1 => (' ', ItemKind::Text),
                _ => (
                    '\u{fffc}',
                    ItemKind::AtomicInline {
                        node: NodeKey::default(),
                        width: LayoutUnit::ZERO,
                        height: LayoutUnit::ZERO,
                        baseline: LayoutUnit::ZERO,
                        vertical_align: VerticalAlign::Baseline,
                        out_of_flow: true,
                    },
                ),
            };
            flow.push_raw(ch, index..index + 1, 0, kind);
        }
        flow.finish_indices();
        let BreakInput {
            visible, original, ..
        } = crate::work::finish(project_break_input(
            &flow,
            &[TextStyle::default()],
            true,
            &mut Default::default(),
        ));
        let state = BreakState::default();
        let found: Vec<_> = (2..visible.text.len())
            .step_by(2)
            .map(|byte| CssBreak {
                byte,
                kind: BreakKind::Soft,
                after_lookahead: state,
                state,
            })
            .collect();
        for seed in [false, true] {
            let style = [TextStyle::default()];
            let restored = crate::work::finish(restore_breaks(
                found.clone(),
                &visible,
                &original,
                &flow,
                &style,
                &[],
                [true; 4],
                &mut Default::default(),
            ));
            let repeated = if seed {
                crate::work::finish(restore_breaks(
                    found.clone(),
                    &visible,
                    &original,
                    &flow,
                    &style,
                    &[],
                    [true; 4],
                    &mut Default::default(),
                ))
                .cells_read
            } else {
                0
            };
            let read = restored.cells_read + repeated;
            println!("{cells} cells, seed {seed}, {read} left-out cells read");
            // A break on each side of every run of places.
            assert_eq!(restored.breaks.len(), 2 * found.len());
            assert!(restored
                .breaks
                .chunks(2)
                .all(|pair| pair[0].byte + 2 * '\u{fffc}'.len_utf8() == pair[1].byte));
            assert_eq!(read <= cells / 2, !seed);
        }
    }
}

async fn breaks_in_flow(
    flow: &Flow,
    styles: &[TextStyle],
    shaper: &mut dyn Shaper,
    clusters: &[usize],
    state: BreakState,
    work: &mut crate::work::Work,
    emit: &mut dyn FnMut(CssBreak),
) -> Vec<Segmentation> {
    let mut recorded = vec![];
    let mut words = vec![];
    let mut start = 0;
    if !flow.text.is_ascii() {
        while start < flow.cells.len() {
            charge!(work);
            let lang = styles[flow.style(start)].lang;
            let mut end = start;
            let mut sa = false;
            while end < flow.cells.len() && styles[flow.style(end)].lang == lang {
                charge!(work);
                let ch = flow.cells[end].ch();
                if !ch.is_ascii() {
                    sa |= line_break_class(ch) == SA;
                }
                end += 1;
            }
            let byte = flow.byte(start);
            if let Some(mut seg) = sa
                .then(|| shaper.word_boundaries(&flow.text[byte..flow.byte(end)], lang))
                .flatten()
            {
                for b in &mut seg.boundaries {
                    charge!(work);
                    *b += byte
                }
                words.extend_from_slice(&seg.boundaries);
                recorded.push(seg)
            }
            start = end;
        }
    }
    let single_config = (styles.len() == 1).then(|| CssLineBreakConfig::from(&styles[0]));
    let config = |byte| {
        single_config
            .unwrap_or_else(|| CssLineBreakConfig::from(&styles[flow.style(flow.index(byte))]))
    };
    tailored_from(&flow.text, config, clusters, &words, state, work, emit).await;
    recorded
}
pub fn tailored(text: &str, config: CssLineBreakConfig, words: &[usize]) -> Vec<CssBreak> {
    let clusters = grapheme::boundaries(text);
    let mut breaks = Vec::with_capacity(clusters.len() / 4 + 2);
    crate::work::finish(tailored_from(
        text,
        |_| config,
        &clusters,
        words,
        BreakState::default(),
        &mut Default::default(),
        &mut |b| breaks.push(b),
    ));
    breaks
}
async fn tailored_from(
    text: &str,
    at: impl Fn(usize) -> CssLineBreakConfig,
    clusters: &[usize],
    words: &[usize],
    mut state: BreakState,
    work: &mut crate::work::Work,
    emit: &mut dyn FnMut(CssBreak),
) {
    let tokens = tokens(
        text,
        |i| matches!(at(i).line_break, LineBreak::Strict | LineBreak::Normal),
        work,
    )
    .await;
    let mut i = 0;
    for byte in clusters.iter().copied().filter(|&b| b != 0) {
        charge!(work);
        while tokens.get(i).is_some_and(|p| p.0 < byte) {
            charge!(work);
            state.push(tokens[i].1);
            i += 1
        }
        let before = text[..byte].chars().next_back().unwrap();
        let config = at(byte - before.len_utf8());
        let a = if before.is_ascii() {
            ASCII_LINE_BREAK[before as usize]
        } else {
            line_break_class(before)
        };
        let kind = if mandatory(a) {
            BreakKind::Forced
        } else if byte == text.len() {
            BreakKind::End
        } else if !wraps(config.white_space) {
            continue;
        } else {
            let after = text[byte..].chars().next().unwrap();
            let b = if after.is_ascii() {
                ASCII_LINE_BREAK[after as usize]
            } else {
                line_break_class(after)
            };
            let right = tokens.get(i).filter(|&&(pos, _)| pos == byte).map(|p| p.1);
            let uax = right.is_some_and(|t| {
                state.allows(
                    t,
                    tokens.get(i + 1).map(|p| p.1),
                    tokens.get(i + 2).map(|p| p.1),
                )
            });
            let word = |c| matches!(c, AL | AI | HL | NU | ID | CJ | JL | JV | JT | H2 | H3 | SA);
            let soft = if mandatory(b) {
                false
            } else if config.line_break == LineBreak::Anywhere
                || config.white_space == WhiteSpace::BreakSpaces && matches!(before, ' ' | '\t')
            {
                true
            } else if matches!(after, ' ' | '\t') || before == '\u{ad}' && after == '\u{ad}' {
                false
            } else if matches!(before, ' ' | '\t' | '\u{ad}') {
                true
            } else if a == SA && b == SA && config.word_break != WordBreak::BreakAll {
                words.binary_search(&byte).is_ok()
            } else if config.word_break == WordBreak::KeepAll
                && word(state.last.unwrap().class)
                && word(b)
            {
                false
            } else if config.word_break == WordBreak::BreakAll
                && word(state.last.unwrap().class)
                && word(b)
            {
                true
            } else if matches!(state.last.map(|t| t.class), Some(HY | HH))
                && state.before.is_some_and(|t| t.ch == '\t')
                && right.is_some_and(|t| matches!(t.class, AL | HL))
            {
                false
            } else if let Some(allow) = css_line_break_override(config, before, after, a, b, word) {
                allow
            } else if before == '/' && after.is_ascii_alphanumeric()
                || before.is_ascii_punctuation() && after == '>'
            {
                false
            } else if before == '-' && after.is_ascii_digit() {
                text[..byte - 1]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric())
            } else {
                uax
            };
            if soft {
                BreakKind::Soft
            } else if config.emergency() && !mandatory(b) {
                BreakKind::Emergency
            } else {
                continue;
            }
        };
        let mut after_lookahead = state;
        if let Some(&(offset, t)) = tokens.get(i) {
            if offset == byte {
                after_lookahead.push(t)
            }
        }
        emit(CssBreak {
            byte,
            kind,
            state,
            after_lookahead,
        });
    }
}

fn css_line_break_override(
    config: CssLineBreakConfig,
    before: char,
    after: char,
    a: C,
    b: C,
    word: impl Fn(C) -> bool,
) -> Option<bool> {
    if config.line_break == LineBreak::Auto {
        return None;
    }
    let cjk = !before.is_ascii()
        && matches!(
            exact_text_tables::script(before),
            exact_text_tables::Script::Han
                | exact_text_tables::Script::Hiragana
                | exact_text_tables::Script::Katakana
        );
    let loose = config.line_break == LineBreak::Loose;
    match after {
        '〜' | '゠' => Some(cjk && !matches!(config.line_break, LineBreak::Strict)),
        '‐' | '–' => {
            Some(loose && (a == ID || config.word_break == WordBreak::BreakAll && word(a)))
        }
        '々' | '〻' | 'ゝ' | 'ゞ' | 'ヽ' | 'ヾ' => Some(loose),
        '・' | '：' | '；' | '･' | '‼' | '⁇' | '⁈' | '⁉' | '！' | '？' => {
            Some(loose && cjk)
        }
        _ if a == IN && b == IN => Some(loose),
        _ if b == PO
            && !after.is_ascii()
            && matches!(east_asian_width(after), Width::A | Width::W | Width::F) =>
        {
            Some(loose && cjk)
        }
        _ => None,
    }
}
