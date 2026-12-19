#![cfg(windows)]
//! Compare the editor's native layout with the LLP 1197 D3 analyzer trial.
#[path = "shaping/caret.rs"]
mod caret;
#[path = "shaping/context.rs"]
mod context;
#[path = "shaping/handles.rs"]
mod handles;
#[path = "shaping/keyboard.rs"]
mod keyboard;
#[path = "shaping/reference.rs"]
mod reference;
#[path = "shaping/retained.rs"]
mod retained;
#[path = "shaping/run.rs"]
mod run;
#[path = "shaping/spans.rs"]
mod spans;

use run::Run;

fn analyzer(native: &reference::Reference) -> Run<'_> {
    Run {
        analyzer: &native.analyzer,
        face: &native.face,
        script: native.script,
        rtl: native.rtl,
        size: 16.,
        locale: &[0],
    }
}

fn compare(case: &str, text: &str) -> Result<(), String> {
    let wide: Vec<_> = text.encode_utf16().collect();
    let native = reference::layout(&wide).map_err(|e| format!("layout {case}: {e}"))?;
    let run = analyzer(&native);
    let output = run.shape(&wide)?;
    let alternate = run.bounded(&wide, 24001)?;
    if alternate != output {
        return Err(format!(
            "{case}: moving the shaping boundary changed the output"
        ));
    }
    let glyphs = &native.glyphs;
    let index = &native.map;
    if output.map != *index || output.glyphs != *glyphs {
        let at = output.glyphs.iter().zip(glyphs).position(|(a, b)| a != b);
        let unit = output.map.iter().zip(index).position(|(a, b)| a != b);
        return Err(format!(
            "{case}: {} glyphs vs {} native, first cluster mismatch {unit:?}, first glyph mismatch {at:?}",
            output.glyphs.len(), glyphs.len()
        ));
    }
    println!(
        "{case} {} units, {} glyphs, {} native runs",
        wide.len(),
        glyphs.len(),
        native.starts.len()
    );
    Ok(())
}

#[test]
fn seeded_one_call_misses_long_runs() -> Result<(), String> {
    for n in [32000, 32001, 65536] {
        compare("Latin", &"a".repeat(n))?;
    }
    Ok(())
}

#[test]
fn joining_letters_keep_their_medial_form_across_draws() -> Result<(), String> {
    let wide: Vec<_> = "ب".repeat(65536).encode_utf16().collect();
    let native = reference::layout(&wide).map_err(|e| e.to_string())?;
    let short = reference::layout(&wide[..31]).map_err(|e| e.to_string())?;
    assert_eq!(native.face, short.face);
    assert_eq!(short.starts, [0]);
    assert_eq!(short.glyphs.len(), 31);
    let start = short.glyphs[0];
    let middle = short.glyphs[1];
    let end = short.glyphs[30];
    assert_ne!(start, middle);
    assert_ne!(middle, end);
    assert!(short.glyphs[1..30].iter().all(|g| *g == middle));
    let run = analyzer(&native);
    let shape = run.shape(&wide)?;
    let other = run.bounded(&wide, 24001)?;
    assert!(shape == other);
    assert_eq!(shape.map, native.map);
    assert!(shape.map.iter().copied().eq(0..wide.len()));
    assert_eq!(shape.glyphs.len(), wide.len());
    let wrapped = reference::render(&wide, Some(572.)).map_err(|e| e.to_string())?;
    assert_eq!(wrapped.face, native.face);
    assert_eq!(wrapped.map, native.map);
    assert!(wrapped.lines.len() > 1);
    // A long native layout can restart joining inside an unbroken line.
    // Only a draw boundary can explain this difference from the short run.
    for reference in [&native, &wrapped] {
        assert_eq!(reference.glyphs.len(), wide.len());
        let mut changes = Vec::new();
        for (at, &g) in reference.glyphs.iter().enumerate() {
            if g == shape.glyphs[at] {
                continue;
            }
            let edge = if g == start {
                at
            } else {
                assert_eq!(g, end, "unexpected form at {at}");
                at + 1
            };
            assert!(
                reference.starts.binary_search(&edge).is_ok(),
                "difference inside a draw at {at}"
            );
            if reference.lines.binary_search(&edge).is_err() {
                changes.push(at);
            }
        }
        println!(
            "{} lines, {} draws, differing glyphs inside lines {changes:?}",
            reference.lines.len(),
            reference.starts.len()
        );
    }
    for (at, &g) in shape.glyphs.iter().enumerate() {
        let expected = match at {
            0 => start,
            i if i + 1 == wide.len() => end,
            _ => middle,
        };
        assert_eq!(g, expected, "joining form at {at}");
    }
    Ok(())
}

#[test]
fn combining_marks_across_odd_boundaries() -> Result<(), String> {
    compare("marks", &"e\u{301}".repeat(32769))
}

#[test]
fn surrogate_pairs_across_odd_boundaries() -> Result<(), String> {
    compare("supplementary", &"🦊".repeat(32769))
}

#[test]
fn lam_alef_across_odd_boundaries() -> Result<(), String> {
    compare("lam-alef", &"لا".repeat(33000))
}

#[test]
fn seeded_overlap_must_match_before_reuse() -> Result<(), String> {
    let text = vec![b'a' as u16; 1536];
    let native = reference::layout(&text).map_err(|e| e.to_string())?;
    let run = analyzer(&native);
    let boundaries = vec![true; text.len() + 1];
    let expected = run.shape(&text[..1024])?;
    for change in 0..5 {
        let mut first = run.shape(&text[..1024])?;
        let mut second = run.shape(&text[512..])?;
        match change {
            0 => second.glyphs[256].id ^= 1,
            1 => second.glyphs[256].advance += 1.,
            2 => second.glyphs[256].offset.ascenderOffset += 1.,
            3 => second.properties[256] ^= 4,
            _ => second.map[256] = second.map[255],
        }
        let reason = first.join(512, second, &boundaries).unwrap_err();
        assert!(reason.contains("disagreed"), "{reason}");
        assert!(first == expected, "failure left a partial result");
    }
    Ok(())
}

#[test]
fn seeded_no_join_inside_one_grapheme() -> Result<(), String> {
    let text = format!("a{}", "\u{301}".repeat(32000));
    let wide: Vec<_> = text.encode_utf16().collect();
    let native = reference::layout(&wide[..1]).map_err(|e| e.to_string())?;
    assert_eq!(
        analyzer(&native).shape(&wide).unwrap_err(),
        "no nearby grapheme boundary"
    );
    Ok(())
}

#[path = "../src/tsf/line/bounds.rs"]
mod bounds;

#[test]
fn seeded_offscreen_baselines_keep_marks_that_reach_the_field() {
    use windows::Win32::Graphics::DirectWrite::*;
    let mut metrics = DWRITE_FONT_METRICS1 {
        glyphBoxTop: 1500,
        glyphBoxBottom: -500,
        ..Default::default()
    };
    metrics.Base.designUnitsPerEm = 1000;
    let offset = |rise| DWRITE_GLYPH_OFFSET {
        ascenderOffset: rise,
        ..Default::default()
    };
    let marks = [offset(14.), offset(-16.)];
    let outside = |y, offsets: &[DWRITE_GLYPH_OFFSET]| {
        bounds::vertical(y, 80., 20., &metrics, offsets).is_none()
    };
    assert!(outside(-25., &[]));
    assert!(!outside(-25., &marks));
    assert!(outside(123., &[]));
    assert!(!outside(123., &marks));
    assert!(!outside(-12., &[]));
    assert!(!outside(112., &[]));
    assert!(outside(-29., &marks));
    assert!(outside(127., &marks));
    assert_eq!(
        bounds::vertical(125., 80., 20., &Default::default(), &[]),
        Some(0..80)
    );
    assert_eq!(
        bounds::vertical(50.5, 80., 20., &metrics, &marks),
        Some(4..79)
    );
    assert_eq!(bounds::vertical(51., 80., 20., &metrics, &[]), Some(19..63));
}

#[test]
fn seeded_many_short_runs_fit_a_bounded_repaint() {
    // Ten rows of Han and flags can reach 269 runs at 96 DPI.
    assert!(bounds::can_sample(268, 402, 2));
    assert!(bounds::can_sample(511, 2047, 1));
    assert!(!bounds::can_sample(512, 400, 1));
    assert!(!bounds::can_sample(268, 2047, 2));
    // A strikethrough takes a run slot even without glyphs.
    assert!(bounds::can_sample(511, 2048, 0));
    assert!(!bounds::can_sample(512, 2048, 0));
}

#[test]
fn seeded_repaint_covers_changed_ink_between_matching_runs() {
    use windows::Win32::Foundation::RECT;
    let band = |left, top, right| RECT {
        left,
        top,
        right,
        bottom: 96,
    };
    let field = band(0, 0, 280);
    let a = ('A', field);
    let old = [a, ('B', band(78, 65, 110)), ('C', band(61, 41, 75))];
    let new = [a, ('D', band(102, 58, 138)), ('C', band(70, 39, 102))];
    let repaint = |before: &[(char, RECT)], after: &[(char, RECT)]| {
        let [ink, extra] = bounds::first_change(before, after, field, 0);
        assert_eq!(extra, RECT::default());
        ink
    };
    assert_eq!(repaint(&old, &new), band(61, 39, 138));
    assert_eq!(repaint(&new, &old), band(61, 39, 138));
    assert_eq!(repaint(&old, &old[..1]), band(61, 41, 110));
    assert_eq!(repaint(&old[..1], &old), band(61, 41, 110));
    assert_eq!(repaint(&old, &old), RECT::default());
    let middle = (
        'Z',
        RECT {
            bottom: 52,
            ..band(41, 20, 75)
        },
    );
    let before = [a, middle, a];
    let after = [a, a];
    assert_eq!(repaint(&before, &after), middle.1);
    assert_eq!(repaint(&after, &before), middle.1);
    assert_eq!(repaint(&[a, a], &[a]), field);
    let replacement = (
        'Y',
        RECT {
            bottom: 60,
            ..band(51, 13, 89)
        },
    );
    let changed = [a, replacement, a];
    assert_eq!(
        repaint(&before, &changed),
        RECT {
            bottom: 60,
            ..band(41, 13, 89)
        }
    );
    assert_eq!(
        bounds::first_change(&before, &changed, field, 12),
        [band(0, 13, 280), RECT::default()]
    );
    let single = |r| [r, RECT::default()];
    let shifted = |after: &[(char, RECT)], rise| bounds::first_change(&old, after, field, rise);
    assert_eq!(shifted(&old, 22), single(band(0, 74, 280)));
    assert_eq!(shifted(&new, 22), single(band(0, 39, 280)));
    assert_eq!(shifted(&new, 60), single(band(0, 36, 280)));
    let exposed = |bottom| RECT { bottom, ..field };
    assert_eq!(shifted(&old, -22), single(exposed(22)));
    let lower = ('X', band(38, 88, 96));
    assert_eq!(
        bounds::first_change(&[a, lower], &[a], field, -22),
        [exposed(22), lower.1]
    );
    assert_eq!(
        bounds::first_change(&[a], &[a, middle], field, 11),
        [band(0, 85, 280), middle.1]
    );
    assert_eq!(
        bounds::first_change(&before, &changed, field, -12),
        single(exposed(60))
    );
    assert_eq!(
        bounds::first_change(&before, &changed, field, -72),
        single(exposed(72))
    );
    assert_eq!(
        repaint(&old, &[a, ('B', band(-12, 24, 310))]),
        band(0, 24, 280)
    );
}

#[test]
fn seeded_highlight_covers_every_selection_without_repainting_whole_rows() {
    use windows::Win32::Foundation::RECT;
    let field = RECT {
        left: 0,
        top: 0,
        right: 406,
        bottom: 110,
    };
    let row = |left, right, top| RECT {
        left,
        right,
        top,
        bottom: top + 22,
    };
    let mut covered = Vec::new();
    let mut painted = vec![false; 406 * 110];
    let mut extend = |boxes: &[RECT]| {
        let dirty = bounds::highlight(&mut covered, boxes, field);
        if let Some(b) = dirty {
            assert!(
                b.left >= 0 && b.top >= 0 && b.right <= field.right && b.bottom <= field.bottom
            );
            for y in b.top..b.bottom {
                for x in b.left..b.right {
                    painted[(y * field.right + x) as usize] = true;
                }
            }
        }
        for b in boxes {
            for y in b.top..b.bottom {
                for x in b.left..b.right {
                    assert!(painted[(y * field.right + x) as usize], "missing {x},{y}");
                }
            }
        }
        dirty
    };
    let first = row(180, 202, 88);
    let start = extend(&[first]).unwrap();
    assert!(start.left > 0 && start.right < field.right && start.top == 88);
    assert!(extend(&[first]).is_none());
    let longer = row(100, 202, 88);
    assert_eq!(extend(&[longer]).unwrap().right, start.left);
    let next = row(370, 406, 66);
    assert_eq!(extend(&[longer, next]).unwrap().bottom, 88);
    assert!(extend(&[first, next]).is_none());
    extend(&[row(55, 330, 88), row(104, 156, 66)]);
    extend(&[row(60, 400, 67)]);
    for top in 0..20 {
        extend(&[row(0, 10, top)]);
    }
    assert!(extend(&[field]).is_none());
}

#[test]
fn seeded_horizontal_ink_includes_advances_offsets_and_both_font_edges() {
    use windows::Win32::Graphics::DirectWrite::*;
    let mut metrics = DWRITE_FONT_METRICS1 {
        glyphBoxLeft: -400,
        glyphBoxRight: 1500,
        ..Default::default()
    };
    metrics.Base.designUnitsPerEm = 1000;
    let offset = |by| DWRITE_GLYPH_OFFSET {
        advanceOffset: by,
        ..Default::default()
    };
    let marks = [offset(0.), offset(-14.)];
    let span = |x, marks: &[DWRITE_GLYPH_OFFSET], rtl| {
        bounds::horizontal(x, 20., &metrics, &[16., -8.], marks, rtl)
    };
    assert_eq!(span(0., &marks, false), -32.0..62.0);
    assert_eq!(span(0., &marks, true), -40.0..54.0);
    assert_eq!(span(-80., &marks, false).end, -18.);
    assert_eq!(span(160., &marks, true).start, 120.);
    assert_eq!(span(-48., &[], false).end, 0.);
    assert_eq!(span(128., &[], true).start, 102.);
    assert_eq!(span(-60., &marks, false).end, 2.);
    assert_eq!(span(140., &marks, true).start, 100.);
    assert!(span(-32., &[], false).end >= 0.);
    assert_eq!(
        bounds::horizontal(200., 20., &Default::default(), &[1.], &[], false),
        f64::NEG_INFINITY..f64::INFINITY
    );
    metrics.glyphBoxLeft = -3000;
    assert!(bounds::horizontal(141., 20., &metrics, &[1.], &[], true).start < 80.);
}

#[path = "../src/tsf/line/color.rs"]
mod color;

#[test]
fn seeded_color_clip_requires_the_whole_glyph_outside_the_strip() {
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
    let clip = D2D_RECT_F {
        left: 0.125,
        top: -0.875,
        right: 1.125,
        bottom: 0.125,
    };
    // At 16 pixels per em the glyph spans -14 to +2 from its baseline.
    // Touching either two-pixel margin requires a draw.
    let outside = |y| color::outside(clip, y, 22., 16.);
    assert!(outside(-5.));
    assert!(!outside(-4.));
    assert!(!outside(38.));
    assert!(outside(39.));
    assert!(!color::outside(clip, 39., 22., 24.));
    assert!(!color::outside(D2D_RECT_F::default(), 39., 22., 16.));
    assert!(!color::outside(
        D2D_RECT_F { right: 0., ..clip },
        -5.,
        22.,
        16.
    ));
}

#[test]
fn seeded_color_reader_keeps_unbounded_glyphs_and_other_faces() -> windows_core::Result<()> {
    use windows_core::Interface;

    let picture = reference::layout(&[0xd83e, 0xdd8a])?;
    let glyph = picture.glyphs[0].id;
    let emoji = picture.face.cast()?;
    let letter = reference::layout(&[65])?.face.cast()?;
    assert_ne!(letter, emoji);
    let batch = color::Batch::default();
    let clipped = |face, y, glyphs: &[u16]| unsafe {
        batch.clipped(face, y, 22., 16., glyphs).unwrap_or(false)
    };
    assert!(!clipped(&emoji, 17., &[glyph]));
    // Glyph zero has no guaranteed color clip. A whole run depends on every glyph.
    assert!(!clipped(&emoji, -50., &[glyph, 0]));
    assert!(!clipped(&letter, -50., &[glyph]));
    Ok(())
}

#[test]
fn seeded_color_runs_join_only_at_the_same_pen() -> windows_core::Result<()> {
    use windows::Win32::Graphics::DirectWrite::*;
    use windows_numerics::Vector2;
    let face = reference::layout(&[65])?.face;
    let other = reference::layout(&[0xd83e, 0xdd8a])?.face;
    assert_ne!(face, other);
    let mut batch = color::Batch::default();
    let mut draws = Vec::new();
    let mut draw = |at: Vector2, run: &DWRITE_GLYPH_RUN| {
        let n = run.glyphCount as usize;
        let ids = unsafe { std::slice::from_raw_parts(run.glyphIndices, n) };
        let steps = unsafe { std::slice::from_raw_parts(run.glyphAdvances, n) };
        if draws.is_empty() {
            assert_eq!(ids, [1, 2, 7]);
            assert_eq!(steps, [1., 1.5, 1.25]);
        }
        draws.push((
            at.X,
            at.Y,
            run.fontEmSize,
            run.fontFace.as_ref() == Some(&face),
            n,
        ));
    };
    assert!(batch.push(
        &face,
        Vector2 { X: 0., Y: 12. },
        16.,
        &[1, 2],
        &[1., 1.5],
        &mut draw,
    ));
    let mut add = |f, x, y, size, n| {
        batch.push(
            f,
            Vector2 { X: x, Y: y },
            size,
            &[7; 129][..n],
            &[1.25; 129][..n],
            &mut draw,
        )
    };
    assert!(add(&face, 2.5, 12., 16., 1));
    assert!(add(&face, 3.875, 12., 16., 1));
    assert!(add(&face, 5.125, 34., 16., 1));
    assert!(add(&face, 6.375, 34., 20., 1));
    assert!(add(&other, 7.625, 34., 20., 1));
    assert!(add(&other, 8.875, 34., 20., 127));
    assert!(add(&other, 167.625, 34., 20., 1));
    assert!(!add(&other, 168.875, 34., 20., 129));
    for advance in [0., -1., 0.1] {
        let at = Vector2 { X: 168.875, Y: 34. };
        assert!(!batch.push(&other, at, 20., &[7], &[advance], &mut draw));
    }
    batch.flush(draw);
    assert_eq!(
        draws,
        [
            (0., 12., 16., true, 3),
            (3.875, 12., 16., true, 1),
            (5.125, 34., 16., true, 1),
            (6.375, 34., 20., true, 1),
            (7.625, 34., 20., false, 128),
            (167.625, 34., 20., false, 1)
        ]
    );
    Ok(())
}
