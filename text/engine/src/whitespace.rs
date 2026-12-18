use crate::items::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::{TextStyle, WhiteSpace};
pub fn collapses(mode: WhiteSpace) -> bool {
    matches!(
        mode,
        WhiteSpace::Normal | WhiteSpace::Nowrap | WhiteSpace::PreLine
    )
}
pub fn wraps(mode: WhiteSpace) -> bool {
    !matches!(mode, WhiteSpace::Pre | WhiteSpace::Nowrap)
}
pub(crate) fn wrapping_mode(style: &TextStyle) -> WhiteSpace {
    if style.text_wrap == exact_layout::TextWrap::Nowrap {
        WhiteSpace::Nowrap
    } else {
        style.white_space
    }
}
pub fn phase_one(items: &Items, styles: &[TextStyle]) -> Flow {
    crate::work::finish(collapsed(
        items,
        styles,
        true,
        true,
        &mut Default::default(),
    ))
}
#[derive(Clone)]
struct RawCell<'a> {
    source: core::ops::Range<usize>,
    ch: char,
    style: usize,
    kind: &'a ItemKind,
}

/// `phase_one`, reading past out-of-flow places when `places` is set: a
/// development paragraph can leave that out (`PlaceRule::Collapsing`).
pub(crate) async fn collapsed(
    items: &Items,
    styles: &[TextStyle],
    places: bool,
    boxes: bool,
    work: &mut crate::work::Work,
) -> Flow {
    // Plain text without collapsible runs or line endings needs no scratch cells.
    if !work.can_wait_for_shaping {
        let mut iter = items.iter();
        if let (Some(first), None) = (iter.next(), iter.next()) {
            if first.kind == ItemKind::Text
                && first.style == 0
                && first.source == first.bytes
                && first.bytes.start == 0
            {
                let s = &items.text()[first.bytes.clone()];
                let mut prev_space = false;
                let needs_collapse = s.bytes().any(|b| {
                    let repeated = prev_space && b == b' ';
                    prev_space = b == b' ';
                    repeated || matches!(b, b'\r' | b'\n' | b'\t')
                });
                if !needs_collapse {
                    return Flow::from_plain_text(s);
                }
            }
        }
    }
    let mut raw: Vec<RawCell> = Vec::with_capacity(items.text().len());
    let mut edges = vec![];
    // The preceding text cell crosses box edges and out-of-flow places.
    // If all the text of a leaf box collapses here, leave its empty paint
    // position at that boundary, as for an authored empty inline.
    let mut last_text = None;
    let mut open = None;
    let mut decorated_root = None;
    let empty = [false, true].map(|decorated| ItemKind::EmptyInline { decorated });
    for item in items.iter() {
        charge!(work);
        if item.bytes.is_empty() {
            if let ItemKind::InlineBoxStart {
                node, paint_only, ..
            } = item.kind
            {
                if !paint_only {
                    decorated_root.get_or_insert(node);
                }
                open = Some((raw.len(), last_text, decorated_root.is_some()));
            } else if let Some((at, before, decorated)) = open.take() {
                let blank = |c: &RawCell| {
                    collapses(styles[c.style].white_space)
                        && (matches!(c.ch, ' ' | '\t')
                            || c.ch == '\n' && styles[c.style].white_space != WhiteSpace::PreLine)
                };
                if boxes
                    && at < raw.len()
                    && before.is_none_or(|i: usize| {
                        blank(&raw[i]) || *raw[i].kind == ItemKind::ForcedBreak
                    })
                    && raw[at..].iter().all(blank)
                {
                    raw.truncate(at + 1);
                    let cell = &mut raw[at];
                    cell.ch = '\u{2060}';
                    cell.kind = &empty[usize::from(decorated)];
                    cell.source.end = item.source.end;
                    last_text = before;
                }
            }
            if matches!(item.kind, ItemKind::InlineBoxEnd { node, .. } if Some(node) == decorated_root)
            {
                decorated_root = None;
            }
            edges.push((raw.len(), item.clone()));
            continue;
        }
        for (i, ch) in items.text()[item.bytes.clone()].char_indices() {
            charge!(work);
            let source = if item.kind == ItemKind::Text {
                item.source.start + i..item.source.start + i + ch.len_utf8()
            } else {
                item.source.clone()
            };
            if !(places && item.kind.place()
                || matches!(
                    item.kind,
                    ItemKind::EmptyInline { .. } | ItemKind::BidiControl(_)
                ))
            {
                last_text = Some(raw.len());
            }
            raw.push(RawCell {
                ch,
                source,
                kind: &item.kind,
                style: item.style,
            });
        }
    }
    let mut flow = Flow::with_capacity(items.text().len(), raw.len());
    let mut edges = edges.into_iter().peekable();
    let mut adjacent_space: Option<usize> = None;
    let wraps_at = |i: usize| wraps(wrapping_mode(&styles[i]));
    let mut leading = true;
    let mut i = 0;
    loop {
        // Edges inside a collapsed run follow the first space kept from it.
        while let Some((_, mut edge)) = edges.next_if(|(at, _)| *at <= i) {
            charge!(work);
            // Closing padding can wrap separately from a leading kept space.
            // Give the edge a paint position inside its own box.
            let closing = match edge.kind {
                ItemKind::InlineBoxEnd {
                    padding_end,
                    border_end,
                    margin_end,
                    ..
                } => padding_end + border_end + margin_end != exact_layout::LayoutUnit::ZERO,
                _ => false,
            };
            if leading
                && closing
                && flow.cells.last().is_some_and(|c| c.ch() == ' ')
                && styles[flow.style(flow.cells.len() - 1)].white_space == WhiteSpace::BreakSpaces
            {
                flow.push_raw(
                    '\u{2060}',
                    edge.source.clone(),
                    edge.style,
                    edge.kind.clone(),
                    leading,
                );
            }
            edge.bytes = flow.text.len()..flow.text.len();
            flow.edges.push(edge);
        }
        let Some(mut c) = raw.get(i).cloned() else {
            break;
        };
        charge!(work);
        let mode = styles[c.style].white_space;
        i += 1;
        if c.ch == '\r' && raw.get(i).is_some_and(|v| v.ch == '\n') {
            c.source.end = raw[i].source.end;
            i += 1
        }
        if c.ch == '\r' {
            c.ch = '\n'
        }
        let mut emit = true;
        if collapses(mode) && matches!(c.ch, ' ' | '\n' | '\t') {
            let mut segment = c.ch == '\n';
            if mode != WhiteSpace::PreLine || !segment {
                while let Some(v) = raw.get(i) {
                    charge!(work);
                    if styles[v.style].white_space != mode
                        || styles[v.style].text_wrap != styles[c.style].text_wrap
                        || !matches!(v.ch, ' ' | '\t' | '\n' | '\r')
                        || mode == WhiteSpace::PreLine && matches!(v.ch, '\n' | '\r')
                    {
                        break;
                    }
                    segment |= matches!(v.ch, '\n' | '\r');
                    c.source.end = v.source.end;
                    i += 1;
                }
                // Empty paint positions and directional controls have no
                // character in the segment-break transformation. The captured
                // wide-letter pairs, like Latin letters, retain one space.
                if segment || mode == WhiteSpace::PreLine {
                    let prev = flow
                        .cells
                        .iter()
                        .rev()
                        .find(|v| {
                            !(places && v.is_place() || v.is_empty_inline() || v.is_bidi_control())
                        })
                        .map(|v| v.ch());
                    let next = raw[i..].iter().find(|v| {
                        !(places && v.kind.place()
                            || matches!(
                                v.kind,
                                ItemKind::EmptyInline { .. } | ItemKind::BidiControl(_)
                            ))
                    });
                    let before_break = next.is_some_and(|v| {
                        matches!(v.ch, '\n' | '\r')
                            && styles[v.style].white_space == WhiteSpace::PreLine
                    });
                    emit = !(segment
                        && (prev == Some('\u{200b}') || next.is_some_and(|v| v.ch == '\u{200b}'))
                        || mode == WhiteSpace::PreLine && (prev == Some('\n') || before_break));
                }
                c.ch = ' ';
                c.kind = &ItemKind::Text;
                // A collapsible space after a collapsible space is removed
                // even across an empty inline's paint position, a bidi
                // control or an out-of-flow box's place, which are not
                // characters of the text (CSS Text 3 §4.1.1).
                if let Some(at) = adjacent_space {
                    // The first space supplies the advance. A later space that
                    // permits wrapping also supplies its line metrics.
                    emit &= flow.cells[at].ch() == ' '
                        && !wraps_at(flow.style(at))
                        && wraps_at(c.style);
                    if emit {
                        flow.cells[at].allow_collapsed_wrap();
                        c.ch = '\u{2060}';
                        c.kind = &empty[0];
                    }
                }
            }
        }
        if emit {
            if matches!(c.kind, ItemKind::EmptyInline { .. }) && !c.source.is_empty() {
                adjacent_space = Some(flow.cells.len());
            } else if !matches!(
                c.kind,
                ItemKind::EmptyInline { .. } | ItemKind::BidiControl(_)
            ) && !(places && c.kind.place())
            {
                if c.ch != ' ' {
                    leading = matches!(c.kind, ItemKind::ForcedBreak);
                }
                adjacent_space = (c.ch == ' ' && collapses(mode)).then_some(flow.cells.len());
            }
            flow.push_raw(c.ch, c.source, c.style, c.kind.clone(), leading);
        }
    }
    flow.finish_indices();
    flow
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trailing {
    Remove,
    Hang,
    Keep,
}
pub fn phase_two(mode: WhiteSpace) -> Trailing {
    match mode {
        WhiteSpace::PreWrap => Trailing::Hang,
        WhiteSpace::BreakSpaces | WhiteSpace::Pre => Trailing::Keep,
        _ => Trailing::Remove,
    }
}

#[inline]
fn is_collapsible_ws(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r')
}

#[inline]
fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{61c}'
    )
}

fn needs_normal_collapse(text: &str) -> bool {
    let mut previous_space = false;
    for (i, ch) in text.chars().filter(|&ch| !is_bidi_control(ch)).enumerate() {
        if matches!(ch, '\t' | '\n' | '\r') || ch == ' ' && (i == 0 || previous_space) {
            return true;
        }
        previous_space = ch == ' ';
    }
    previous_space
}

/// Collapses ASCII collapsible whitespace (`' '`, `'\t'`, `'\n'`, `'\r'`) under
/// CSS Text 3 `white-space: normal` single-line rules (`LLP 1233.000` D2).
///
/// Normalizes `\r\n` and `\r` to segment breaks, preserves `ItemKind::BidiControl`
/// characters in place while treating them as transparent to run adjacency,
/// `U+200B` adjacency, and edge trimming, preserves `U+00A0`, `U+3000`, and
/// vertical controls (`U+000B`, `U+000C`, `U+0085`, `U+2028`, `U+2029`), and
/// returns `Cow::Borrowed(text)` without allocating when already normalized.
pub fn collapse_normal(text: &str) -> alloc::borrow::Cow<'_, str> {
    if !needs_normal_collapse(text) {
        return alloc::borrow::Cow::Borrowed(text);
    }
    let mut out = alloc::string::String::with_capacity(text.len());
    let mut prev_non_bidi: Option<char> = None;
    let mut iter = text.char_indices().peekable();
    while let Some(&(idx, ch)) = iter.peek() {
        if !is_collapsible_ws(ch) {
            out.push(ch);
            if !is_bidi_control(ch) {
                prev_non_bidi = Some(ch);
            }
            iter.next();
            continue;
        }
        let run_start = idx;
        let mut run_end = idx;
        let mut has_break = false;
        while let Some(&(j, c)) = iter.peek() {
            if !is_collapsible_ws(c) && !is_bidi_control(c) {
                break;
            }
            has_break |= matches!(c, '\n' | '\r');
            run_end = j + c.len_utf8();
            iter.next();
        }
        let next_non_bidi = iter.peek().map(|&(_, c)| c);
        let at_edge = prev_non_bidi.is_none() || next_non_bidi.is_none();
        let drop_for_zwsp =
            has_break && (prev_non_bidi == Some('\u{200b}') || next_non_bidi == Some('\u{200b}'));
        if !at_edge && !drop_for_zwsp {
            out.push(' ');
        }
        for c in text[run_start..run_end].chars() {
            if is_bidi_control(c) {
                out.push(c);
            }
        }
    }
    alloc::borrow::Cow::Owned(out)
}

#[test]
fn collapse_scratch_borrows_the_inline_payload() {
    assert!(size_of::<RawCell>() <= 5 * size_of::<usize>());
}
