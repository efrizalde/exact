use super::{analyzer, caret, reference};
use exact_layout as api;
use exact_text::{
    edit::{EditReceipt, ParagraphState},
    lines::{Line, Settings},
};
use exact_windows_editor::{tsf::Store, Document, Field};
use windows::Win32::{Foundation::HWND, Graphics::DirectWrite::*};
use windows_core::{w, BOOL};

fn check(
    state: &ParagraphState,
    format: &IDWriteTextFormat,
    factory: &IDWriteFactory,
    width: f32,
    rtl: bool,
    insertion: Option<caret::Stop>,
) -> Result<caret::Stop, Box<dyn std::error::Error>> {
    let text = state.text();
    let wide: Vec<_> = text.encode_utf16().collect();
    let layout = unsafe { factory.CreateTextLayout(&wide, format, width, f32::MAX)? };
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe { layout.GetMetrics(&mut metrics)? };
    let lines = state.lines();
    assert_eq!(lines.len(), metrics.lineCount as usize);
    assert!(lines.len() >= 3);
    let scale = unsafe { format.GetFontSize() } / 16.;
    let pitch = (22. * scale).round();
    if let Some(edge) = insertion {
        let (row, left) = caret::locate(text, lines, edge, |_| rtl).expect("edited position");
        let units = text[..edge.byte].encode_utf16().count() as u32;
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        let (mut x, mut y) = (0., 0.);
        unsafe { layout.HitTestTextPosition(units, false, &mut x, &mut y, &mut hit)? };
        assert_eq!(row, (y / pitch).round() as usize);
        assert!(
            (x - left).abs() <= 0.02,
            "after edit at {units} on row {row}: {x} vs {left}"
        );
    }
    let mut last = None;
    for (i, line) in lines.iter().enumerate() {
        let row = caret::Row::new(text, line, |_| rtl).expect("measured row");
        let first = line.glyphs[0].glyph.advance;
        for x in [
            0.,
            first / 2.,
            first,
            9.,
            26.,
            width / 2.,
            width,
            width + 10.,
        ] {
            let stop = row
                .hit(x)
                .expect("point outside the line uses the nearest edge");
            let y = (i as f32 + 0.5) * pitch;
            let mut hit = DWRITE_HIT_TEST_METRICS::default();
            let (mut trailing, mut inside) = (BOOL::default(), BOOL::default());
            unsafe { layout.HitTestPoint(x, y, &mut trailing, &mut inside, &mut hit)? };
            let after = trailing.as_bool();
            let expected = hit.textPosition + if after { hit.length } else { 0 };
            let units = text[..stop.byte].encode_utf16().count() as u32;
            assert_eq!(
                (units, stop.trailing),
                (expected, after),
                "row {i} at {x} rtl={rtl}"
            );
            let (index, left) = caret::locate(text, lines, stop, |_| rtl).expect("caret edge");
            let (mut nx, mut ny) = (0., 0.);
            unsafe {
                layout.HitTestTextPosition(hit.textPosition, after, &mut nx, &mut ny, &mut hit)?;
            }
            assert_eq!(index, i);
            assert_eq!((ny / pitch).round() as usize, index);
            // A native paragraph can keep kerning across a soft wrap.
            // Measure the last advance with the line's own context.
            if !rtl && stop.trailing && stop.byte == line.source.end {
                let source: Vec<_> = text[line.source.clone()].encode_utf16().collect();
                let single = unsafe { factory.CreateTextLayout(&source, format, width, f32::MAX)? };
                unsafe {
                    single.HitTestTextPosition(
                        source.len() as u32,
                        false,
                        &mut nx,
                        &mut ny,
                        &mut hit,
                    )?
                };
            }
            assert!((nx - left).abs() <= 0.02, "row {i} at {x}: {nx} vs {left}");
            if x == 9. {
                last = Some(stop);
            }
        }
    }
    Ok(last.unwrap())
}

fn check_incomplete(text: &str, first: &Line) {
    let reject = |line: &Line| assert!(caret::Row::new(text, line, |_| false).is_none());
    let mut bad = first.clone();
    bad.origin = api::LayoutUnit::from_raw(64);
    reject(&bad);
    bad = first.clone();
    bad.glyphs[0].source.end = text.len() + 1;
    reject(&bad);
    bad = first.clone();
    bad.glyphs[0].glyph.advance = 0.;
    reject(&bad);
}

#[test]
fn seeded_wrapped_carets_survive_insert_and_undo() -> Result<(), Box<dyn std::error::Error>> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let field = Field {
        session: 1,
        generation: 1,
        node: 1,
    };
    for (phrase, insert) in [
        ("Waving", "X"),
        ("e\u{301}", "e\u{301}"),
        ("אבגד", "ה"),
        ("אבגד ", "ה"),
        ("🦊", "🦊"),
    ] {
        let base = phrase.repeat(48).trim_end().to_owned();
        let face = reference::layout(&base.encode_utf16().collect::<Vec<_>>())?;
        for dpi in [96, 120, 144, 192] {
            let scale = dpi as f32 / 96.;
            let mut run = analyzer(&face);
            run.size *= scale;
            let width = 144. * scale;
            let pitch = (22. * scale).round();
            let format = unsafe {
                let format = factory.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    run.size,
                    w!(""),
                )?;
                format.SetLineSpacing(
                    DWRITE_LINE_SPACING_METHOD_UNIFORM,
                    pitch,
                    (17. * scale).round(),
                )?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
                format
            };
            let style = api::TextStyle {
                white_space: api::WhiteSpace::PreWrap,
                overflow_wrap: api::OverflowWrap::Anywhere,
                font: api::FontStyle {
                    size: run.size,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut state = ParagraphState::new(
                base.clone(),
                style,
                Settings {
                    width: api::LayoutUnit::from_raw((width * 64.) as i32),
                    ..Default::default()
                },
                api::Epoch(0),
                &mut run,
                None,
            )
            .unwrap();
            let compare = |state: &ParagraphState, edge| {
                check(state, &format, &factory, width, face.rtl, edge)
            };
            let before = compare(&state, None)?;
            if phrase == "Waving" && dpi == 96 {
                check_incomplete(&base, &state.lines()[0]);
            }
            let at = before.byte;
            let mut doc = Document::new(field, 1, &base).unwrap();
            let offset = base[..at].encode_utf16().count();
            doc.select(offset..offset).unwrap();
            let store = Store::multiline(HWND::default(), doc);
            store.enable_history();
            let original = state.lines().to_vec();
            for (end, units, new_text) in [
                (at, 0, insert),
                (at + insert.len(), insert.encode_utf16().count(), ""),
            ] {
                if new_text.is_empty() {
                    assert!(store.undo()?);
                } else {
                    store.insert(new_text)?;
                }
                let mut edits = store.take_edits();
                assert_eq!(edits.len(), 1);
                let change = edits.pop().unwrap();
                assert_eq!(change.replaced, offset..offset + units);
                assert_eq!(change.inserted, new_text);
                state
                    .apply(
                        EditReceipt {
                            range: at..end,
                            new_text: change.inserted,
                            epoch: api::Epoch(change.revision),
                        },
                        &mut run,
                        None,
                    )
                    .unwrap();
                assert_eq!(state.text(), store.value()?);
                let selected = store.selection();
                let edge = caret::Stop {
                    byte: at + new_text.len(),
                    trailing: false,
                };
                assert_eq!(
                    selected.start,
                    state.text()[..edge.byte].encode_utf16().count()
                );
                let stop = compare(&state, Some(edge))?;
                if new_text.is_empty() {
                    assert_eq!(stop, before);
                    assert_eq!(state.lines(), original);
                }
            }
        }
    }
    Ok(())
}
