use super::{analyzer, reference};
use exact_layout as api;
use std::ops::Range;

fn request(text: &str, target: Range<usize>, rtl: bool) -> api::ShapeRequest<'_> {
    api::ShapeRequest {
        paragraph: text,
        shared: None,
        context: target.clone(),
        target,
        font: api::FontId(1),
        features: Default::default(),
        level: api::BidiLevel(u8::from(rtl)),
        script: Default::default(),
        lang: Default::default(),
    }
}

fn check_edge(text: &str, prefix: &str) -> Result<(), String> {
    let wide: Vec<_> = text.encode_utf16().collect();
    let native = reference::layout(&wide).map_err(|e| e.to_string())?;
    let run = analyzer(&native);
    let count = prefix.encode_utf16().count();
    let short = run.shape(&wide[..count])?;
    let long = run.shape(&wide)?;
    let edge = long.map[count];
    assert!(edge > 0 && long.map[count - 1] < edge);
    let last = short.glyphs.last().unwrap();
    let joined = long.glyphs[edge - 1];
    println!(
        "{prefix} canBreakShapingAfter={} isolated=({}, {}) joined=({}, {})",
        long.properties[count - 1] & 4 != 0,
        last.id,
        last.advance,
        joined.id,
        joined.advance
    );
    let mut cache = super::run::Contexts::default();
    for (end, expected) in [
        (prefix.len(), short.glyphs.as_slice()),
        (text.len(), &long.glyphs[..edge]),
    ] {
        let mut q = request(text, 0..prefix.len(), native.rtl);
        q.context.end = end;
        let result = run.request(&q)?;
        assert_eq!(cache.request(&run, &q)?, result);
        assert_eq!(cache.request(&run, &q)?, result);
        assert!(q.accepts(&result));
        assert!(result.unsafe_to_break.is_none() && result.unsafe_to_concat.is_none());
        assert_eq!(result.glyphs.len(), expected.len());
        for (i, g) in result.glyphs.iter().enumerate() {
            let index = if native.rtl {
                expected.len() - 1 - i
            } else {
                i
            };
            let raw = expected[index];
            assert_eq!(g.id, u32::from(raw.id));
            assert_eq!(g.advance, raw.advance);
            assert_eq!(g.x_offset, raw.offset.advanceOffset);
            assert_eq!(g.y_offset, raw.offset.ascenderOffset);
        }
    }
    assert_eq!(cache.hits, 2);
    Ok(())
}

#[test]
fn seeded_same_glyph_can_move_at_a_japanese_line_end() -> Result<(), String> {
    check_edge("でございます", "でご")
}

#[test]
fn seeded_joining_changes_the_last_arabic_letter() -> Result<(), String> {
    check_edge("بببب", "بب")
}

#[test]
fn projection_preserves_paragraph_bytes_across_long_surrogate_runs() -> Result<(), String> {
    let face =
        reference::layout(&"🦊".encode_utf16().collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    let run = analyzer(&face);
    let text = format!("a{}b", "🦊".repeat(32769));
    let last = text.len() - 1;
    for at in [1 + 15900 * 4, last - 8] {
        let mut q = request(&text, at..at + 8, false);
        q.context = 1..last;
        let got = run.request(&q)?;
        assert!(q.accepts(&got));
        assert_eq!(got.glyphs.len(), 2);
        for (i, g) in got.glyphs.iter().enumerate() {
            assert_eq!(g.cluster as usize, at + 4 * i);
            assert_eq!(g.id, face.glyphs[0].id as u32);
        }
    }
    Ok(())
}

#[test]
fn seeded_projection_cannot_cut_a_cluster() -> Result<(), String> {
    let text = "e\u{301}";
    let wide: Vec<_> = text.encode_utf16().collect();
    let face = reference::layout(&wide).map_err(|e| e.to_string())?;
    let run = analyzer(&face);
    assert_eq!(run.shape(&wide)?.map, [0, 0]);
    for target in [0..1, 1..text.len()] {
        let mut q = request(text, target, false);
        q.context = 0..text.len();
        assert_eq!(
            run.request(&q).unwrap_err(),
            "target splits a shaped cluster"
        );
    }
    Ok(())
}

// A single script and face, resolved by the native layout for this text.
impl api::Shaper for super::run::Run<'_> {
    fn shape(&mut self, q: &api::ShapeRequest<'_>) -> api::ShapedRun {
        assert_eq!(q.font, api::FontId(1).at_size(self.size));
        self.request(q).unwrap()
    }

    fn fallback(
        &mut self,
        text: &str,
        style: &api::FontStyle,
        _: api::Lang,
    ) -> Vec<(Range<usize>, api::FontId)> {
        vec![(0..text.len(), api::FontId(1).at_size(style.size))]
    }

    fn metrics(&mut self, font: api::FontId) -> api::FontMetrics {
        let mut fm = Default::default();
        unsafe { self.face.GetMetrics(&mut fm) };
        let scale = font.size() / fm.designUnitsPerEm as f32;
        api::FontMetrics {
            ascent: scale * fm.ascent as f32,
            descent: scale * fm.descent as f32,
            line_gap: scale * fm.lineGap as f32,
            x_height: scale * fm.xHeight as f32,
            alphabetic_baseline: 0.,
            ideographic_baseline: -scale * fm.descent as f32,
            hanging_baseline: scale * fm.ascent as f32,
        }
    }

    fn word_boundaries(&mut self, _: &str, _: api::Lang) -> Option<api::Segmentation> {
        None
    }

    fn capabilities(&self) -> api::ShaperCapabilities {
        api::ShaperCapabilities {
            range_in_context: true,
            ..Default::default()
        }
    }
}

// Each row records the scale in DPI, the inclusive width interval in DIPs,
// six line numbers and six trailing edges in 1/64 px. See LLP 1197 D3.
#[test]
#[ignore = "requires the recorded Yu Gothic UI Regular metrics"]
fn seeded_hiragana_edits_match_chrome() -> Result<(), String> {
    use exact_text::{
        edit::{EditReceipt, ParagraphState},
        lines::Settings,
    };

    let text = "でございます";
    let prefix = "でご";
    let face =
        reference::layout(&text.encode_utf16().collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    let mut run = analyzer(&face);
    let mut cases = [96, 120, 144, 192]
        .into_iter()
        .flat_map(|dpi| (16..=80).map(move |width| (dpi, width)));
    for row in include_str!("yu-gothic-ui.txt").lines() {
        let values: Vec<i32> = row.split_whitespace().map(|v| v.parse().unwrap()).collect();
        assert_eq!(values.len(), 15);
        let (dpi, first, last) = (values[0], values[1], values[2]);
        let (rows, edges) = values[3..].split_at(6);
        run.size = 16. * dpi as f32 / 96.;
        for width in first..=last {
            assert_eq!(cases.next(), Some((dpi, width)));
            let mut style = api::TextStyle::default();
            style.font.size = run.size;
            let settings = Settings {
                width: api::LayoutUnit::from_raw(width * dpi * 64 / 96),
                ..Default::default()
            };
            let mut state = ParagraphState::new(
                prefix.to_owned(),
                style,
                settings,
                api::Epoch(1),
                &mut run,
                None,
            )
            .unwrap();
            let before = state.lines().to_vec();
            let append = EditReceipt {
                range: prefix.len()..prefix.len(),
                new_text: text[prefix.len()..].to_owned(),
                epoch: api::Epoch(2),
            };
            state.apply(append, &mut run, None).unwrap();
            let mut characters = text.char_indices();
            let mut i = 0;
            for (number, line) in state.lines().iter().enumerate() {
                assert!(line.shape_failure.is_none() && !line.glyphs.is_empty());
                let mut x = 0.;
                for g in &line.glyphs {
                    let (start, ch) = characters.next().unwrap();
                    assert_eq!(g.source, start..start + ch.len_utf8());
                    assert_eq!(
                        number as i32, rows[i],
                        "row at {dpi} DPI, {width} DIPs, character {i}"
                    );
                    x += g.glyph.advance;
                    let expected = edges[i] as f32 / 64.;
                    assert!(
                        (x - expected).abs() <= 0.02,
                        "{dpi} DPI, {width} DIPs, character {i}: {x} vs {expected}"
                    );
                    i += 1;
                }
                assert_eq!(line.used.raw(), edges[i - 1]);
            }
            assert_eq!(characters.next(), None);
            let remove = EditReceipt {
                range: prefix.len()..text.len(),
                new_text: String::new(),
                epoch: api::Epoch(3),
            };
            state.apply(remove, &mut run, None).unwrap();
            assert_eq!(state.lines(), before);
        }
    }
    assert_eq!(cases.next(), None);
    Ok(())
}

#[test]
fn seeded_equal_offsets_cannot_identify_a_shaping_buffer() {
    let source = "ab\u{200b}c";
    let matches = |text: &str| {
        let q = request(text, 0..text.len(), false);
        super::run::matches_source(&q, source, 2..5, 2..5)
    };
    assert!(matches("\u{200b}"));
    assert!(!matches(""));
    assert!(!matches("‐"));
    assert!(!matches("\u{200d}"));

    let mut q = request("b\u{200b}c", 1..4, false);
    assert!(super::run::matches_source(&q, source, 1..6, 2..5));
    q.context = 0..5;
    assert!(!super::run::matches_source(&q, source, 1..6, 2..5));
}

#[test]
fn seeded_repeated_context_keeps_the_requested_clusters() -> Result<(), String> {
    let context = "ae\u{301}b";
    let text = format!("{context} {context}");
    let native =
        reference::layout(&text.encode_utf16().collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    let mut run = analyzer(&native);
    let mut cache = super::run::Contexts::default();
    let full = request(&text, 0..context.len(), false);
    let first = run.request(&full)?;
    assert_eq!(cache.request(&run, &full)?, first);
    let start = context.len() + 1;
    let mut second = request(&text, start + 1..text.len(), false);
    second.context = start..text.len();
    second.font = api::FontId(3).at_size(run.size);
    assert_eq!(cache.request(&run, &second)?, run.request(&second)?);
    assert_eq!(cache.hits, 1);
    second.target.start += 1;
    assert!(cache.request(&run, &second).is_err());
    assert_eq!(cache.hits, 2);
    run.size *= 2.;
    let large = cache.request(&run, &full)?;
    assert_eq!(large, run.request(&full)?);
    assert_ne!(first, large);
    run.locale = &[101, 110, 0];
    assert_eq!(cache.request(&run, &full)?, run.request(&full)?);
    run.rtl = true;
    let rtl = request(&text, 0..context.len(), true);
    assert_eq!(cache.request(&run, &rtl)?, run.request(&rtl)?);
    assert_eq!(cache.hits, 2);
    Ok(())
}

#[test]
fn seeded_shaping_storage_stops_at_the_edit_budget() -> Result<(), String> {
    let native = reference::layout(&[b'a' as u16]).map_err(|e| e.to_string())?;
    let run = analyzer(&native);
    let mut cache = super::run::Contexts::default();
    let mut check = |text: &str, hits| -> Result<(), String> {
        let q = request(text, 0..text.len(), false);
        let fresh = run.request(&q)?;
        assert_eq!(cache.request(&run, &q)?, fresh);
        assert_eq!(cache.request(&run, &q)?, fresh);
        assert_eq!(cache.hits, hits);
        Ok(())
    };
    check(&"a".repeat(65), 0)?;
    for n in 0..129 {
        check(&format!("word {n}"), (n + 1).min(128))?;
    }
    Ok(())
}
