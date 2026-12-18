use super::*;

pub(super) fn format(factory: &IDWriteFactory, scale: f32) -> Result<IDWriteTextFormat> {
    family_format(factory, w!("Segoe UI"), scale)
}

fn family_format(
    factory: &IDWriteFactory,
    family: windows_core::PCWSTR,
    scale: f32,
) -> Result<IDWriteTextFormat> {
    unsafe {
        let format = factory.CreateTextFormat(
            family,
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            16. * scale,
            w!(""),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
        format.SetLineSpacing(
            DWRITE_LINE_SPACING_METHOD_UNIFORM,
            (22. * scale).round(),
            (17. * scale).round(),
        )?;
        Ok(format)
    }
}

pub(super) fn rows(layout: &IDWriteTextLayout) -> Result<Vec<DWRITE_LINE_METRICS>> {
    unsafe {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        let mut rows = vec![DWRITE_LINE_METRICS::default(); metrics.lineCount as usize];
        let mut count = 0;
        layout.GetLineMetrics(Some(&mut rows), &mut count)?;
        assert_eq!(count, metrics.lineCount);
        Ok(rows)
    }
}

fn plain(unit: u16) -> bool {
    use exact_text_tables::{
        bidi_class, grapheme_break_class, script, BidiClass, GraphemeBreakClass, Script,
    };
    let Some(c) = char::from_u32(unit.into()) else {
        return false;
    };
    c == ' '
        || (c.is_alphabetic()
            && matches!(bidi_class(c), BidiClass::L | BidiClass::R | BidiClass::AL)
            && matches!(script(c), Script::Latin | Script::Hebrew | Script::Arabic)
            && grapheme_break_class(c) == GraphemeBreakClass::Other)
}

// A trial for the last seven visible rows. Keep an extra row
// even when the edit removes the last row. Require another word
// boundary before the edited row to isolate the first word from it.
fn restart(text: &[u16], changed: &[u16], rows: &[DWRITE_LINE_METRICS]) -> Option<(usize, usize)> {
    let last = text.len() - rows.last()?.length as usize;
    if !changed.starts_with(&text[..last])
        || !text.iter().chain(&changed[last..]).copied().all(plain)
    {
        return None;
    }
    let mut start = text.len();
    for (row, metrics) in rows.iter().enumerate().rev().take(16) {
        start -= metrics.length as usize;
        if rows.len() - row >= 9
            && start > 0
            && text[start - 1] == u16::from(b' ')
            && text[start] != u16::from(b' ')
            && text[start..last].contains(&u16::from(b' '))
        {
            return Some((row, start));
        }
    }
    None
}

// Compare draws in visual order on both sides of the restart.
pub(super) fn draws(layout: &IDWriteTextLayout, start: usize, top: f32) -> Result<Vec<Draw>> {
    let capture = capture(&[]);
    unsafe {
        layout.Draw(
            None,
            &capture.to_interface::<IDWriteTextRenderer>(),
            0.,
            top,
        )?;
    }
    let mut draws = capture.draws.take();
    for draw in &mut draws {
        draw.start += start;
    }
    Ok(draws)
}

pub(super) fn caret(
    layout: &IDWriteTextLayout,
    at: usize,
    trailing: bool,
    start: usize,
    top: f32,
) -> Result<(f32, f32, DWRITE_HIT_TEST_METRICS)> {
    let (mut x, mut y) = (0., 0.);
    let mut hit = DWRITE_HIT_TEST_METRICS::default();
    unsafe { layout.HitTestTextPosition((at - start) as u32, trailing, &mut x, &mut y, &mut hit)? };
    hit.textPosition += start as u32;
    hit.top += top;
    Ok((x, y + top, hit))
}

fn hit(
    layout: &IDWriteTextLayout,
    x: f32,
    y: f32,
    start: usize,
    top: f32,
) -> Result<(bool, bool, DWRITE_HIT_TEST_METRICS)> {
    let (mut hit, trailing, inside) = runs::probe(layout, x, y - top)?;
    hit.textPosition += start as u32;
    hit.top += top;
    Ok((trailing, inside, hit))
}

fn verify(
    old: &IDWriteTextLayout,
    full: &IDWriteTextLayout,
    tail: &IDWriteTextLayout,
    prefix: &[DWRITE_LINE_METRICS],
    start: usize,
    len: usize,
) -> Result<()> {
    let mut actual = prefix.to_vec();
    actual.extend(rows(tail)?);
    assert_eq!(actual, rows(full)?);
    let top: f32 = prefix.iter().map(|row| row.height).sum();
    let mut joined = draws(old, 0, 0.)?;
    joined.retain(|r| r.start < start);
    joined.extend(draws(tail, start, top)?);
    let expected = draws(full, 0, 0.)?;
    assert_eq!(joined.len(), expected.len());
    for (actual, want) in joined.iter().zip(&expected) {
        assert_eq!(actual, want, "at {}", want.start);
    }
    // A selection spanning the cut must keep every visual rectangle,
    // including ones that run right to left on the previous row.
    let bottom = actual.iter().map(|r| r.height).sum();
    let cut = start as u32;
    for from in [cut - 1, cut - prefix.last().unwrap().length] {
        for end in [cut + 1, len as u32] {
            let (mut selection, _) = runs::query(old, from..cut, 0., 0.0..top, None)?;
            let (mut rest, _) = runs::query(tail, 0..end - cut, 0., top..bottom, None)?;
            for hit in &mut rest {
                hit.textPosition += cut;
            }
            selection.extend(rest);
            let (expected, _) = runs::query(full, from..end, 0., 0.0..bottom, None)?;
            assert_eq!(selection, expected);
        }
    }
    let width = unsafe { full.GetMaxWidth() };
    let pitch = actual[0].height;
    for y in [
        top - 1.,
        top,
        top + pitch * 0.5,
        (actual.len() as f32 - 0.5) * pitch,
    ] {
        let (part, base, offset) = if y < top {
            (old, 0, 0.)
        } else {
            (tail, start, top)
        };
        for x in (-1..=width.ceil() as i32 + 1).step_by(7) {
            assert_eq!(
                hit(part, x as f32, y, base, offset)?,
                hit(full, x as f32, y, 0, 0.)?
            );
        }
    }
    for at in start - 1..=len {
        let (part, base, y) = if at < start {
            (old, 0, 0.)
        } else {
            (tail, start, top)
        };
        for trailing in [false, true] {
            assert_eq!(
                caret(part, at, trailing, base, y)?,
                caret(full, at, trailing, 0, 0.)?,
                "at {at} trailing {trailing}"
            );
        }
    }
    Ok(())
}

#[test]
fn seeded_tail_reflow_requires_a_word_boundary_and_plain_directional_text() -> Result<()> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let format = format(&factory, 1.)?;
    let body = "Latin עברית كتب ".repeat(100);
    for (open, close) in [
        ("(", ")"),
        ("\u{2067}", "\u{2069}"),
        ("\u{202b}", "\u{202c}"),
        ("e\u{301}", ""),
        ("🦊", ""),
        ("", "\t"),
    ] {
        let wide: Vec<_> = format!("{open}{body}{close}").encode_utf16().collect();
        let old = unsafe { factory.CreateTextLayout(&wide, &format, 144., f32::MAX)? };
        assert_eq!(
            restart(&wide, &wide, &rows(&old)?),
            None,
            "{open:?} {close:?}"
        );
    }
    let plain: Vec<_> = body.encode_utf16().collect();
    let old = unsafe { factory.CreateTextLayout(&plain, &format, 144., f32::MAX)? };
    let lines = rows(&old)?;
    let mut changed = plain.clone();
    changed[0] = b'X' as u16;
    assert_eq!(restart(&plain, &changed, &lines), None);
    changed[0] = plain[0];
    changed.push(0x2067);
    assert_eq!(restart(&plain, &changed, &lines), None);
    for input in ["W".repeat(2000), "short".into()] {
        let wide: Vec<_> = input.encode_utf16().collect();
        let old = unsafe { factory.CreateTextLayout(&wide, &format, 144., f32::MAX)? };
        assert_eq!(restart(&wide, &wide, &rows(&old)?), None);
    }
    Ok(())
}

#[test]
fn seeded_tail_reflow_matches_native_layout() -> Result<()> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    for scale in [1., 1.25, 1.5, 2.] {
        let format = format(&factory, scale)?;
        for width in [144., 219.5, 406., 572.] {
            for phrase in [
                "Latin עברית كتب ",
                "A paragraph with words and spaces ",
                "עברית كتب Latin ",
            ] {
                let text = format!("{}كتب", phrase.repeat(64));
                let wide: Vec<_> = text.encode_utf16().collect();
                let width = width * scale;
                let layout =
                    |s: &[u16]| unsafe { factory.CreateTextLayout(s, &format, width, f32::MAX) };
                let old = layout(&wide)?;
                let lines = rows(&old)?;
                for (delete, insert) in [(0, "X"), (0, "ب"), (0, " בית"), (1, ""), (1, "W")] {
                    let mut changed = wide[..wide.len() - delete].to_vec();
                    changed.extend(insert.encode_utf16());
                    let (row, start) = restart(&wide, &changed, &lines).expect("no candidate");
                    assert!(row > 0 && (9..=16).contains(&(lines.len() - row)));
                    assert_eq!(wide[start - 1], b' ' as u16);
                    let full = layout(&changed)?;
                    let tail = layout(&changed[start..])?;
                    verify(&old, &full, &tail, &lines[..row], start, changed.len())?;
                }
            }
        }
    }
    Ok(())
}

// The original layout stays alive during a sequence of edits. Only
// the current suffix may supply draws after its starting position.
struct Ending {
    row: usize,
    start: usize,
    layout: IDWriteTextLayout,
}

// Symbol fonts can map the first word differently after a restart
// even when every line breaks at the same position.
fn text_font(format: &IDWriteTextFormat) -> Result<bool> {
    unsafe {
        let collection = format.GetFontCollection()?;
        let mut name = vec![0; format.GetFontFamilyNameLength() as usize + 1];
        format.GetFontFamilyName(&mut name)?;
        let (mut index, mut found) = (0, BOOL::default());
        collection.FindFamilyName(windows_core::PCWSTR(name.as_ptr()), &mut index, &mut found)?;
        if !found.as_bool() {
            return Ok(false);
        }
        let font = collection.GetFontFamily(index)?.GetFirstMatchingFont(
            format.GetFontWeight(),
            format.GetFontStretch(),
            format.GetFontStyle(),
        )?;
        Ok(!font.IsSymbolFont().as_bool())
    }
}

struct Paragraph {
    text: Vec<u16>,
    // Each style change gets a new format. Never mutate a shared one.
    format: IDWriteTextFormat,
    text_font: bool,
    original: IDWriteTextLayout,
    lines: Vec<DWRITE_LINE_METRICS>,
    ending: Option<Ending>,
}

impl Paragraph {
    fn new(
        factory: &IDWriteFactory,
        text: Vec<u16>,
        format: &IDWriteTextFormat,
        width: f32,
    ) -> Result<Self> {
        let original = unsafe { factory.CreateTextLayout(&text, format, width, f32::MAX)? };
        Ok(Self {
            lines: rows(&original)?,
            original,
            text,
            format: format.clone(),
            text_font: text_font(format)?,
            ending: None,
        })
    }

    fn candidate(
        &self,
        text: &[u16],
        format: &IDWriteTextFormat,
        width: f32,
    ) -> Option<(usize, usize)> {
        if !self.text_font
            || self.format != *format
            || unsafe { self.original.GetMaxWidth() } != width
        {
            return None;
        }
        let mut cut = restart(&self.text, text, &self.lines)?;
        // Moving forward could expose stale rows in the original.
        // Moving back is safe because the prefix is still unchanged.
        if let Some(end) = &self.ending {
            cut = cut.min((end.row, end.start));
        }
        (text.len() - cut.1 <= 4096).then_some(cut)
    }

    fn reuse(
        &mut self,
        factory: &IDWriteFactory,
        text: &[u16],
        format: &IDWriteTextFormat,
        width: f32,
    ) -> Result<bool> {
        let Some((row, start)) = self.candidate(text, format, width) else {
            return Ok(false);
        };
        let layout = unsafe { factory.CreateTextLayout(&text[start..], format, width, f32::MAX)? };
        let lines = rows(&layout)?;
        if lines.len() > 16 {
            return Ok(false);
        }
        self.lines.truncate(row);
        self.lines.extend(lines);
        self.text.clear();
        self.text.extend_from_slice(text);
        self.ending = Some(Ending { row, start, layout });
        Ok(true)
    }

    fn update(
        &mut self,
        factory: &IDWriteFactory,
        text: Vec<u16>,
        format: &IDWriteTextFormat,
        width: f32,
    ) -> Result<()> {
        if !self.reuse(factory, &text, format, width)? {
            *self = Self::new(factory, text, format, width)?;
        }
        Ok(())
    }
}

fn check_reuse(p: &Paragraph, end: &Ending, full: &IDWriteTextLayout) -> Result<()> {
    verify(
        &p.original,
        full,
        &end.layout,
        &p.lines[..end.row],
        end.start,
        p.text.len(),
    )?;
    let pitch = p.lines[0].height;
    let height = pitch * 7.;
    let bottom = p.lines.len() as f32 * pitch;
    let split = end.row as f32 * pitch;
    let cut = end.start as u32;
    let len = p.text.len() as u32;
    let visible = |m: &&DWRITE_HIT_TEST_METRICS| m.top < height && m.top + m.height > 0.;
    for y in [
        0.,
        height - split - 1.,
        pitch * 0.5 - split,
        -split,
        height - bottom,
    ] {
        let clip = Some((height, pitch));
        let (prefix, _) = runs::query(&p.original, 0..cut, 0., y..y + split, clip)?;
        let (mut rest, _) =
            runs::query(&end.layout, 0..len - cut, 0., y + split..y + bottom, clip)?;
        for hit in &mut rest {
            hit.textPosition += cut;
        }
        let (expected, _) = runs::query(full, 0..len, 0., y..y + bottom, None)?;
        assert!(
            prefix
                .iter()
                .chain(&rest)
                .filter(visible)
                .eq(expected.iter().filter(visible)),
            "scrolled selection at {y}"
        );
    }
    Ok(())
}

#[test]
fn seeded_rows_survive_typing_and_undo() -> std::result::Result<(), Box<dyn std::error::Error>> {
    use exact_windows_editor::{tsf::Store, Document, Field};
    use windows::Win32::Foundation::HWND;

    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let face = format(&factory, 1.)?;
    let width = 144.;
    let initial = "Latin עברית كتب ".repeat(80) + "draft";
    let mut doc = Document::new(
        Field {
            session: 1,
            generation: 1,
            node: 1,
        },
        1,
        &initial,
    )
    .unwrap();
    let at = initial.encode_utf16().count();
    doc.select(at..at).unwrap();
    let store = Store::multiline(HWND::default(), doc);
    store.enable_history();
    let wide = || -> Result<Vec<u16>> { Ok(store.value()?.encode_utf16().collect()) };
    let mut p = Paragraph::new(&factory, wide()?, &face, width)?;
    let mut reused = [0; 2];
    for step in 0..96 {
        if step < 48 {
            store.insert([" Windows", " בית", " كتب"][step % 3])?;
        } else {
            assert!(store.undo()?);
        }
        let text = wide()?;
        assert_eq!(store.selection(), text.len()..text.len());
        let full = unsafe { factory.CreateTextLayout(&text, &face, width, f32::MAX)? };
        p.update(&factory, text.clone(), &face, width)?;
        assert_eq!(p.text, text);
        assert_eq!(p.lines, rows(&full)?);
        if let Some(end) = &p.ending {
            assert!(p.lines.len() - end.row <= 16);
            assert!(p.text.len() - end.start <= 4096);
            check_reuse(&p, end, &full)?;
            reused[step / 48] += 1;
        } else {
            assert_eq!(draws(&p.original, 0, 0.)?, draws(&full, 0, 0.)?);
        }
    }
    assert_eq!(store.value()?, initial);
    // Exercise repeated reuse and a fresh start in both directions.
    assert!(reused.iter().all(|&n| (24..48).contains(&n)), "{reused:?}");

    let larger = format(&factory, 1.25)?;
    for (font, w, reuse) in [
        (&face, width, true),
        (&face, 206., false),
        (&larger, 206., false),
        (&larger, 206., true),
    ] {
        store.insert("s")?;
        p.update(&factory, wide()?, font, w)?;
        assert_eq!(p.ending.is_some(), reuse);
    }
    let mut paste = wide()?;
    paste.extend(std::iter::repeat_n(b' ' as u16, 4096));
    assert!(restart(&p.text, &paste, &p.lines).is_some());
    assert!(p.candidate(&paste, &larger, 206.).is_none());
    store.insert("\u{301}")?;
    p.update(&factory, wide()?, &larger, 206.)?;
    assert!(p.ending.is_none());
    Ok(())
}

// A completed background layout can be several keystrokes behind.
// Never publish its earlier text, even if its line breaks still fit.
fn catch_up(
    mut ready: Paragraph,
    factory: &IDWriteFactory,
    current: &[u16],
    format: &IDWriteTextFormat,
    width: f32,
) -> Result<Option<Paragraph>> {
    if !current.starts_with(&ready.text) || !ready.reuse(factory, current, format, width)? {
        return Ok(None);
    }
    Ok(Some(ready))
}

#[test]
fn seeded_late_layout_only_catches_up_with_appends() -> Result<()> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let face = format(&factory, 1.)?;
    let width = 406.;
    let text = "Latin עברית كتب ".repeat(80) + "draft";
    let snapshot = || Paragraph::new(&factory, text.encode_utf16().collect(), &face, width);
    for ending in ["draf", "drain", "draft\u{301}"] {
        let changed: Vec<_> = text.replace("draft", ending).encode_utf16().collect();
        assert!(
            catch_up(snapshot()?, &factory, &changed, &face, width)?.is_none(),
            "{ending}"
        );
    }
    let current: Vec<_> = format!("{text} Windows בית كتب Windows בית كتب")
        .encode_utf16()
        .collect();
    assert!(catch_up(snapshot()?, &factory, &current, &face, 219.5)?.is_none());
    let larger = format(&factory, 1.25)?;
    assert!(catch_up(snapshot()?, &factory, &current, &larger, width)?.is_none());
    let p = catch_up(snapshot()?, &factory, &current, &face, width)?.expect("append");
    assert_eq!(p.text, current);
    let end = p.ending.as_ref().unwrap();
    let full = unsafe { factory.CreateTextLayout(&current, &face, width, f32::MAX)? };
    check_reuse(&p, end, &full)
}

#[test]
fn seeded_restarts_require_a_known_text_font() -> Result<()> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    for (name, reuse) in [
        (w!("Symbol"), false),
        (w!("Segoe MDL2 Assets"), false),
        (w!("Missing layout trial font"), false),
        (w!("Segoe UI"), true),
        (w!("Arial"), true),
    ] {
        let format = family_format(&factory, name, 1.)?;
        let width = 42.;
        let body = "אב ة مسجد لا רחל House אב ".repeat(23) + "draft";
        let wide: Vec<_> = body.encode_utf16().collect();
        let mut p = Paragraph::new(&factory, wide.clone(), &format, width)?;
        assert!(restart(&wide, &wide, &p.lines).is_some());
        let mut text = wide;
        text.push(u16::from(b'X'));
        p.update(&factory, text.clone(), &format, width)?;
        assert_eq!(p.ending.is_some(), reuse);
        let full = unsafe { factory.CreateTextLayout(&text, &format, width, f32::MAX)? };
        if let Some(end) = &p.ending {
            check_reuse(&p, end, &full)?;
        } else {
            assert_eq!(draws(&p.original, 0, 0.)?, draws(&full, 0, 0.)?);
        }
    }
    Ok(())
}
