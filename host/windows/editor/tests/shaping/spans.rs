use exact_text::grapheme;
use std::ops::Range;

// A short prefix can precede one long run. Use ordinary fallback for
// the first four runs before paying for grapheme boundaries and retries.
// The callback receives a UTF-16 source, an offset in it and a count.
pub fn map_fonts<T: Clone>(
    text: &[u16],
    mut map: impl FnMut(&[u16], u32, u32) -> Result<(u32, T), String>,
) -> Result<Vec<(Range<u32>, T)>, String> {
    let units = u32::try_from(text.len()).map_err(|_| "paragraph too long")?;
    let mut edges = Vec::new();
    let mut cache = std::collections::HashMap::<&[u16], (u32, T)>::new();
    let mut out = Vec::new();
    let mut at = 0;
    while at < units {
        let mut count = if out.len() < 4 { units - at } else { 32 };
        loop {
            let stop = at.saturating_add(count).min(units);
            let end = if stop == units {
                units
            } else {
                if edges.is_empty() {
                    edges = grapheme_stops(text)?;
                }
                edges[edges.partition_point(|&p| p < stop)]
            };
            count = end - at;
            // Only identical, self-contained calls share a reply. Each
            // paragraph has one locale, direction and set of font options.
            let (n, font) = if count <= 64 && edges.binary_search(&at).is_ok() {
                let part = &text[at as usize..end as usize];
                if let Some(hit) = cache.get(part) {
                    hit.clone()
                } else {
                    let value = map(part, 0, count)?;
                    if cache.len() < 128 {
                        cache.insert(part, value.clone());
                    }
                    value
                }
            } else {
                map(text, at, count)?
            };
            if n == 0 || n > count {
                return Err(format!(
                    "invalid fallback length {n} for {count} units at {at}"
                ));
            }
            // A run at or within one unit of the cut may continue.
            if end < units && count - n <= 1 {
                count = count.saturating_mul(4);
                continue;
            }
            out.push((at..at + n, font));
            at += n;
            break;
        }
    }
    Ok(out)
}

// A history belongs to one ordinary field. Its key covers the font
// collection generation, style, direction and locale of the source.
pub struct FontHistory<K, T> {
    context: K,
    answers: std::collections::HashMap<Box<[u16]>, (u32, T)>,
}

pub fn adjacent_fonts<K: PartialEq, T: Clone>(
    previous: &mut Option<FontHistory<K, T>>,
    context: K,
    text: &[u16],
    mut map: impl FnMut(&[u16], u32, u32) -> Result<(u32, T), String>,
) -> Result<Vec<(Range<u32>, T)>, String> {
    let mut old = previous
        .take()
        .filter(|p| p.context == context)
        .map(|p| p.answers)
        .unwrap_or_default();
    let mut next = std::collections::HashMap::<Box<[u16]>, (u32, T)>::new();
    let spans = map_fonts(text, |source, at, count| {
        // Only isolated sources have identical observable positions after an edit.
        if source.len() == text.len() {
            return map(source, at, count);
        }
        if let Some(answer) = next.get(source) {
            return Ok(answer.clone());
        }
        if next.len() == 2048 {
            return map(source, at, count);
        }
        let (key, answer) = if let Some(hit) = old.remove_entry(source) {
            hit
        } else {
            (Box::from(source), map(source, at, count)?)
        };
        next.insert(key, answer.clone());
        Ok(answer)
    })?;
    if !next.is_empty() {
        *previous = Some(FontHistory {
            context,
            answers: next,
        });
    }
    Ok(spans)
}

#[test]
fn seeded_shifted_font_calls_require_complete_sources_and_the_same_style() {
    let mut previous = None;
    let mut edited = (0x4e00..0x5200).collect::<Vec<u16>>();
    let mut check = |text: &[u16], context: (&'static str, u32), expected| {
        let mut calls = 0;
        let runs = adjacent_fonts(&mut previous, context, text, |source, at, count| {
            calls += 1;
            let last = source[(at + count - 1) as usize];
            Ok((1, (context, last)))
        })
        .unwrap();
        assert_eq!(runs.len(), text.len());
        for (i, (range, answer)) in runs.iter().enumerate() {
            let end = if i < 4 {
                text.len()
            } else {
                (i + 32).min(text.len())
            };
            assert_eq!(range.clone(), i as u32..i as u32 + 1);
            assert_eq!(*answer, (context, text[end - 1]));
        }
        assert_eq!(calls, expected);
    };
    let style = ("ja", 1);
    check(&edited, style, 1024);
    edited.insert(512, 88);
    check(&edited, style, 36);
    edited.remove(512);
    check(&edited, style, 35);
    check(&edited, ("zh", 1), 1024);
    check(&edited, ("zh", 2), 1024);
    check(&[], style, 0);
    check(&edited, style, 1024);
}

#[test]
fn seeded_font_history_limits_entries_and_discards_failed_updates() {
    let text: Vec<u16> = (0x4e00..0x5700).collect();
    let mut previous = None;
    for expected in [2304, 256] {
        let mut calls = 0;
        let runs = adjacent_fonts(&mut previous, (), &text, |_, _, _| {
            calls += 1;
            Ok((1, ()))
        })
        .unwrap();
        assert_eq!(runs.len(), 2304);
        assert_eq!(calls, expected);
    }
    let failed = adjacent_fonts(&mut previous, (), &text, |_, _, _| Err("no mapping".into()));
    assert!(failed.is_err());
    assert!(previous.is_none());
}

fn grapheme_stops(text: &[u16]) -> Result<Vec<u32>, String> {
    let mut state = grapheme::GraphemeState::default();
    let mut index = 0;
    let mut stops = Vec::new();
    for ch in char::decode_utf16(text.iter().copied()) {
        let ch = ch.map_err(|_| "invalid UTF-16")?;
        if state.advance(ch) {
            stops.push(index);
        }
        index += ch.len_utf16() as u32;
    }
    stops.push(index);
    Ok(stops)
}

#[test]
fn seeded_font_queries_leave_short_prefixes_alone() {
    let mut text = vec![1, 2, 3];
    text.resize(65_539, 4);
    let mut calls = 0;
    let runs = map_fonts(&text, |source, at, count| {
        calls += 1;
        let id = source[at as usize];
        let n = if id == 4 { count } else { 1 };
        Ok((n, id))
    })
    .unwrap();
    assert_eq!(runs.last(), Some(&(3..65_539, 4)));
    assert_eq!(calls, 4, "retried a single long run");
}

#[test]
fn seeded_short_font_runs_avoid_repeated_scans_of_the_tail() {
    let text: Vec<_> = "東京へ。東京で。".repeat(256).encode_utf16().collect();
    let mut offered = 0;
    let mut calls = 0;
    let runs = map_fonts(&text, |source, at, count| {
        calls += 1;
        offered += count as usize;
        let pair = &source[at as usize..(at + count.min(2)) as usize];
        Ok((1, (pair[0], pair.get(1).copied())))
    })
    .unwrap();
    assert_eq!(runs.len(), text.len());
    for (i, (range, id)) in runs.into_iter().enumerate() {
        assert_eq!(range, i as u32..i as u32 + 1);
        assert_eq!(id, (text[i], text.get(i + 1).copied()));
    }
    assert!(
        offered <= 5 * text.len(),
        "{offered} units offered for {}",
        text.len()
    );
    assert!(calls <= 48, "{calls} calls");
}

#[test]
fn seeded_font_requests_grow_past_a_tentative_boundary() {
    for cluster in ["🦊", "a\u{301}", "👩\u{200d}🚀", "क्\u{200d}ष"] {
        let sample = format!("東京京都{}{cluster}{}東", "a".repeat(31), "b".repeat(500));
        let text: Vec<_> = sample.encode_utf16().collect();
        let last = text.len() as u32 - 1;
        let mut calls = 0;
        let runs = map_fonts(&text, |source, at, count| {
            calls += 1;
            let id = source[at as usize];
            if id == u16::from(b'a') {
                assert!(
                    count >= 31 + cluster.encode_utf16().count() as u32,
                    "split {cluster}"
                );
                Ok((count.min(last - 4), id))
            } else {
                Ok((1, id))
            }
        })
        .unwrap();
        assert_eq!(runs.len(), 6);
        assert_eq!(runs[4].0, 4..last);
        assert!((7..=12).contains(&calls), "{calls} calls");
    }
    assert!(map_fonts(&[65], |_, _, _| Ok((0, ()))).is_err());
    assert!(map_fonts(&[65], |_, _, _| Ok((2, ()))).is_err());
    assert!(map_fonts::<()>(&[65], |_, _, _| Err("mapping failed".into())).is_err());
}

// Each span names the UTF-16 start of the native run whose analysis it uses.
// The caller supplies sorted, distinct script, direction and face boundaries.
pub fn spans(
    text: &str,
    cuts: &[u32],
    mut covers: impl FnMut(u32, &str) -> bool,
) -> Result<Vec<(Range<u32>, u32)>, &'static str> {
    if let &[0, end] = cuts {
        return Ok(vec![(0..end, 0)]);
    }
    let mut out: Vec<(Range<u32>, u32)> = Vec::with_capacity(cuts.len());
    let mut start = 0;
    let mut run = 0;
    for bytes in grapheme::boundaries(text).windows(2) {
        let cluster = &text[bytes[0]..bytes[1]];
        let end = start + cluster.encode_utf16().count() as u32;
        while cuts[run + 1] <= start {
            run += 1;
        }
        let first = run;
        while cuts[run + 1] < end {
            run += 1;
        }
        let selected = if first == run {
            cuts[first]
        } else {
            cuts[first..=run]
                .iter()
                .copied()
                .find(|&at| covers(at, cluster))
                .ok_or("no mapped face covers the whole grapheme")?
        };
        if let Some((last, _)) = out.last_mut().filter(|(_, at)| *at == selected) {
            last.end = end;
        } else {
            out.push((start..end, selected));
        }
        start = end;
    }
    Ok(out)
}

#[test]
fn seeded_fallback_cannot_split_a_base_from_its_marks() {
    let text = "🦊aX\u{948}\u{902}ब";
    let cuts = [0, 2, 4, 5, 7];
    let mut tried = Vec::new();
    let got = spans(text, &cuts, |run, grapheme| {
        assert_eq!(grapheme, "X\u{948}\u{902}");
        tried.push(run);
        run == 5
    })
    .unwrap();
    assert_eq!(got, [(0..2, 0), (2..3, 2), (3..7, 5)]);
    assert_eq!(tried, [2, 4, 5]);
    assert!(spans(text, &cuts, |_, _| false).is_err());
    let first = spans(text, &cuts, |_, _| true).unwrap();
    assert_eq!(first, [(0..2, 0), (2..6, 2), (6..7, 5)]);
}

#[test]
fn seeded_script_changes_inside_joined_emoji_keep_one_span() {
    let text = "a👩\u{200d}🚀z";
    let got = spans(text, &[0, 1, 3, 4, 6, 7], |run, grapheme| {
        assert_eq!(grapheme, "👩\u{200d}🚀");
        run == 3
    })
    .unwrap();
    assert_eq!(got, [(0..1, 0), (1..6, 3), (6..7, 6)]);
}
