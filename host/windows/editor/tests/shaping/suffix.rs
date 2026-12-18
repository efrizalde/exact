use super::*;
use exact_windows_editor::{Document, Edit, Field};

const FIELD: Field = Field {
    session: 1,
    generation: 1,
    node: 1,
};
const MAX_UNITS: usize = 4096;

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
    boundary(text, rows)
}

fn boundary(text: &[u16], rows: &[DWRITE_LINE_METRICS]) -> Option<(usize, usize)> {
    let last = text.len() - rows.last()?.length as usize;
    let mut start = text.len();
    for (row, metrics) in rows.iter().enumerate().rev().take(16) {
        start -= metrics.length as usize;
        if text.len() - start > MAX_UNITS {
            return None;
        }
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
    eligible: bool,
    revision: u64,
    original: IDWriteTextLayout,
    lines: Vec<DWRITE_LINE_METRICS>,
    ending: Option<Ending>,
}

impl Paragraph {
    fn new(
        factory: &IDWriteFactory,
        mut text: Vec<u16>,
        format: &IDWriteTextFormat,
        width: f32,
    ) -> Result<Self> {
        let original = unsafe { factory.CreateTextLayout(&text, format, width, f32::MAX)? };
        let eligible = text_font(format)? && text.iter().copied().all(plain);
        let mut lines = rows(&original)?;
        // The cut never advances. Reserve once so extending either
        // vector cannot move the prefix during a keystroke.
        if eligible {
            text.reserve_exact(MAX_UNITS);
            lines.reserve_exact(16);
        }
        Ok(Self {
            lines,
            original,
            text,
            format: format.clone(),
            eligible,
            revision: 0,
            ending: None,
        })
    }

    fn edit(
        &mut self,
        factory: &IDWriteFactory,
        edit: &Edit,
        format: &IDWriteTextFormat,
        width: f32,
    ) -> Result<bool> {
        if edit.field != FIELD || edit.composing || edit.revision != self.revision + 1 {
            return Ok(false);
        }
        let changed = self.reuse(
            factory,
            edit.replaced.clone(),
            edit.inserted.encode_utf16(),
            format,
            width,
        )?;
        if changed {
            self.revision = edit.revision;
        }
        Ok(changed)
    }

    fn reuse(
        &mut self,
        factory: &IDWriteFactory,
        at: std::ops::Range<usize>,
        inserted: impl Iterator<Item = u16>,
        format: &IDWriteTextFormat,
        width: f32,
    ) -> Result<bool> {
        if !self.eligible
            || self.format != *format
            || unsafe { self.original.GetMaxWidth() } != width
            || at.start > at.end
            || at.end > self.text.len()
            || at.start < self.text.len() - self.lines.last().unwrap().length as usize
        {
            return Ok(false);
        }
        let Some(mut cut) = boundary(&self.text, &self.lines) else {
            return Ok(false);
        };
        // Moving forward could expose stale rows in the original.
        if let Some(end) = &self.ending {
            cut = cut.min((end.row, end.start));
        }
        let (row, start) = cut;
        let retained = self.text.len() - start - at.len();
        let mut text = Vec::with_capacity(MAX_UNITS);
        text.extend_from_slice(&self.text[start..at.start]);
        for (i, unit) in inserted.enumerate() {
            if retained + i >= MAX_UNITS || !plain(unit) {
                return Ok(false);
            }
            text.push(unit);
        }
        text.extend_from_slice(&self.text[at.end..]);
        let layout = unsafe { factory.CreateTextLayout(&text, format, width, f32::MAX)? };
        let lines = rows(&layout)?;
        if lines.len() > 16 {
            return Ok(false);
        }
        self.lines.truncate(row);
        self.lines.extend(lines);
        self.text.truncate(start);
        self.text.extend(text);
        self.ending = Some(Ending { row, start, layout });
        Ok(true)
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
    use exact_windows_editor::tsf::Store;
    use windows::Win32::Foundation::HWND;

    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let face = format(&factory, 1.)?;
    let width = 144.;
    let initial = "Latin עברית كتب ".repeat(80) + "draft";
    let mut doc = Document::new(FIELD, 1, &initial).unwrap();
    let at = initial.encode_utf16().count();
    doc.select(at..at).unwrap();
    let store = Store::multiline(HWND::default(), doc);
    store.enable_history();
    let wide = || -> Result<Vec<u16>> { Ok(store.value()?.encode_utf16().collect()) };
    let mut p = Paragraph::new(&factory, wide()?, &face, width)?;
    let update = |p: &mut Paragraph, font: &IDWriteTextFormat, width| -> Result<()> {
        let edits = store.take_edits();
        assert_eq!(edits.len(), 1);
        if store.is_composing() || !p.edit(&factory, &edits[0], font, width)? {
            *p = Paragraph::new(&factory, wide()?, font, width)?;
            p.revision = edits[0].revision;
        }
        Ok(())
    };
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
        update(&mut p, &face, width)?;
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
        update(&mut p, font, w)?;
        assert_eq!(p.ending.is_some(), reuse);
    }
    store.insert("\u{301}")?;
    update(&mut p, &larger, 206.)?;
    assert!(p.ending.is_none());
    Ok(())
}

// A completed background layout can be several keystrokes behind.
// Never publish its earlier text, even if its line breaks still fit.
fn catch_up(
    mut ready: Paragraph,
    factory: &IDWriteFactory,
    current: &[u16],
    revision: u64,
    format: &IDWriteTextFormat,
    width: f32,
) -> Result<Option<Paragraph>> {
    let Some(append) = current.strip_prefix(ready.text.as_slice()) else {
        return Ok(None);
    };
    let len = ready.text.len();
    if !ready.reuse(factory, len..len, append.iter().copied(), format, width)? {
        return Ok(None);
    }
    ready.revision = revision;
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
            catch_up(snapshot()?, &factory, &changed, 1, &face, width)?.is_none(),
            "{ending}"
        );
    }
    let mut doc = Document::new(FIELD, 1, &text).unwrap();
    for _ in 0..2 {
        doc.replace(doc.units()..doc.units(), " Windows בית كتب")
            .unwrap();
    }
    let mut current = vec![0; doc.units()];
    doc.read(0..doc.units(), &mut current).unwrap();
    let revision = doc.revision();
    assert!(catch_up(snapshot()?, &factory, &current, revision, &face, 219.5)?.is_none());
    let larger = format(&factory, 1.25)?;
    assert!(catch_up(snapshot()?, &factory, &current, revision, &larger, width)?.is_none());
    let mut p = catch_up(snapshot()?, &factory, &current, revision, &face, width)?.expect("append");
    assert_eq!(p.text, current);
    let end = p.ending.as_ref().unwrap();
    let full = unsafe { factory.CreateTextLayout(&current, &face, width, f32::MAX)? };
    check_reuse(&p, end, &full)?;
    let edit = doc
        .replace(doc.units()..doc.units(), " W")
        .unwrap()
        .unwrap();
    assert!(p.edit(&factory, &edit, &face, width)?);
    current.extend(" W".encode_utf16());
    assert_eq!(p.text, current);
    Ok(())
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
        let len = p.text.len();
        if !p.reuse(
            &factory,
            len..len,
            text[len..].iter().copied(),
            &format,
            width,
        )? {
            p = Paragraph::new(&factory, text.clone(), &format, width)?;
        }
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

#[test]
fn seeded_restart_requires_the_next_edit_in_this_field() -> Result<()> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let face = format(&factory, 1.)?;
    let width = 406.;
    let body = "Latin עברית كتب ".repeat(4096) + "draft";
    let mut doc = Document::new(FIELD, 1, &body).unwrap();
    let len = doc.units();
    let mut p = Paragraph::new(&factory, body.encode_utf16().collect(), &face, width)?;
    let saved = (p.text.as_ptr(), p.lines.as_ptr());
    let first = doc.replace(len..len, " בית").unwrap().unwrap();
    let second = doc
        .replace(doc.units()..doc.units(), " كتب")
        .unwrap()
        .unwrap();
    let mut skipped = first.clone();
    skipped.revision += 1;
    let mut stale = first.clone();
    stale.field.generation += 1;
    let mut composing = first.clone();
    composing.composing = true;
    let mut before = first.clone();
    before.replaced = 0..1;
    let mut isolate = first.clone();
    isolate.inserted.push('\u{2067}');
    for edit in [&skipped, &stale, &composing, &before, &isolate] {
        assert!(!p.edit(&factory, edit, &face, width)?);
        assert!(p.ending.is_none());
    }
    let paste = std::iter::repeat_n(b' ' as u16, MAX_UNITS).chain(std::iter::once_with(|| {
        panic!("read past the suffix budget")
    }));
    assert!(!p.reuse(&factory, len..len, paste, &face, width)?);
    assert!(p.edit(&factory, &first, &face, width)?);
    assert!(!p.edit(&factory, &first, &face, width)?);
    assert!(p.edit(&factory, &second, &face, width)?);
    // Preserve the letter after a replacement inside the final word.
    let at = doc.units() - 2;
    let third = doc.replace(at..at + 1, "لا").unwrap().unwrap();
    assert!(p.edit(&factory, &third, &face, width)?);
    assert_eq!(saved, (p.text.as_ptr(), p.lines.as_ptr()));
    let mut wide = vec![0; doc.units()];
    doc.read(0..doc.units(), &mut wide).unwrap();
    assert!(
        p.text == wide,
        "the replacement changed the surrounding text"
    );
    let full = unsafe { factory.CreateTextLayout(&wide, &face, width, f32::MAX)? };
    check_reuse(&p, p.ending.as_ref().unwrap(), &full)?;
    // A disallowed character well outside the inspected rows rules out reuse.
    let initial: Vec<_> = format!("\t{}", &body[1..]).encode_utf16().collect();
    let mut bad = Paragraph::new(&factory, initial, &face, width)?;
    assert!(!bad.edit(&factory, &first, &face, width)?);
    Ok(())
}
