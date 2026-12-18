use super::*;
use std::{cell::Cell, mem::ManuallyDrop};
use windows_core::{implement, ComObject, Interface, Ref};

#[implement(ITfCompositionSink)]
struct Sink;

impl ITfCompositionSink_Impl for Sink_Impl {
    fn OnCompositionTerminated(&self, _: u32, _: Ref<ITfComposition>) -> Result<()> {
        Ok(())
    }
}

enum Action {
    Begin(i32, i32, &'static str),
    Convert(ITfComposition, String),
    Commit(ITfComposition),
    Replace,
    Reassert,
    Select(i32, i32),
    Narrow(ITfComposition),
    End(ITfComposition),
}

#[implement(ITfEditSession)]
struct Session {
    context: ITfContext,
    action: Action,
    started: Cell<Option<ITfComposition>>,
}

impl ITfEditSession_Impl for Session_Impl {
    fn DoEditSession(&self, cookie: u32) -> Result<()> {
        unsafe {
            let range = self.context.GetStart(cookie)?;
            let span = range.cast::<ITfRangeACP>()?;
            let text = [0x6771, 0x4eac];
            let (start, length) = match &self.action {
                Action::Begin(at, count, word) => {
                    span.SetExtent(*at, *count)?;
                    let owner = self.context.cast::<ITfContextComposition>()?;
                    let sink: ITfCompositionSink = Sink.into();
                    self.started
                        .set(Some(owner.StartComposition(cookie, &range, &sink)?));
                    return range.SetText(cookie, 0, &word.encode_utf16().collect::<Vec<_>>());
                }
                Action::Convert(composition, word) => {
                    return composition.GetRange()?.SetText(
                        cookie,
                        0,
                        &word.encode_utf16().collect::<Vec<_>>(),
                    );
                }
                Action::Commit(composition) => {
                    composition.EndComposition(cookie)?;
                    (2, 2)
                }
                Action::Replace => {
                    span.SetExtent(2, 1)?;
                    range.SetText(cookie, 0, &text)?;
                    (2, 2)
                }
                Action::Reassert => {
                    span.SetExtent(3, 1)?;
                    return range.SetText(cookie, 0, &text[1..]);
                }
                Action::Select(start, length) => (*start, *length),
                Action::Narrow(composition) => {
                    span.SetExtent(3, 0)?;
                    return composition.ShiftStart(cookie, &range);
                }
                Action::End(composition) => return composition.EndComposition(cookie),
            };
            span.SetExtent(start, length)?;
            let selection = TF_SELECTION {
                range: ManuallyDrop::new(Some(range)),
                style: TF_SELECTIONSTYLE {
                    ase: TF_AE_START,
                    ..Default::default()
                },
            };
            let result = self
                .context
                .SetSelection(cookie, std::slice::from_ref(&selection));
            drop(ManuallyDrop::into_inner(selection.range));
            result
        }
    }
}

fn write(binding: &Binding, action: Action) -> Result<Option<ITfComposition>> {
    let session = ComObject::new(Session {
        context: binding.context().clone(),
        action,
        started: Cell::default(),
    });
    unsafe {
        binding
            .context()
            .RequestEditSession(
                binding.client(),
                &session.to_interface::<ITfEditSession>(),
                TF_ES_SYNC | TF_ES_READWRITE,
            )?
            .ok()?;
    }
    Ok(session.started.take())
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_redo_keeps_the_selection_at_unlock() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = "🦊京 ".to_owned() + &"Latin עברית كتب ".repeat(2048);
    for compose in [true, false] {
        let (store, binding, line) = shown(hwnd, &text)?;
        let write = |action| write(&binding, action);
        if compose {
            let composition = write(Action::Begin(2, 1, "東京"))?.unwrap();
            assert_eq!(store.composition(), Some(2..4));
            assert!(!store.undo()?);
            draw(hwnd, &line, &store)?;
            assert_eq!(query(&binding, 2)?.2, Some(2));
            write(Action::Commit(composition))?;
        } else {
            write(Action::Replace)?;
        }
        assert!(!store.is_composing());
        let selected = || -> Result<_> {
            draw(hwnd, &line, &store)?;
            Ok((store.selected_text()?, store.painted_selection()))
        };
        assert_eq!(selected()?, ("東京".into(), Some((2..4, 2))));
        // A selection in a later write lock must leave Redo alone.
        write(Action::Select(0, 0))?;
        assert_eq!(store.selection(), 0..0);
        assert!(store.undo()?);
        assert_eq!(store.value()?, text);
        assert_eq!(store.selection(), 2..2);
        assert!(!store.undo()?);
        if compose {
            let length = text.encode_utf16().count();
            store.set_limit(length);
            let rejected = write(Action::Begin(2, 1, "東京"))?.unwrap();
            write(Action::Commit(rejected))?;
            assert!(!store.is_composing());
            assert_eq!(store.value()?, text);
            assert_eq!(store.selection(), 2..2);
            assert_eq!(store.history_steps(), (false, true));
            store.set_limit(length + 1);
        }
        assert!(store.redo()?);
        assert_eq!(
            selected()?,
            ("東京".into(), Some((2..4, 2))),
            "compose={compose}"
        );
        store.navigate(Motion::Right, true)?;
        assert_eq!(store.selected_text()?, "京");
    }
    Ok(())
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_neighbors_stay_outside_a_narrowed_composition() -> Result<()> {
    use exact_windows_editor::tsf::CompositionEvent::*;
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = "🦊京Q!".to_owned() + &"Latin עברית كتب ".repeat(2048);
    let (store, binding, line) = shown(hwnd, &text)?;
    store.observe_compositions();
    let write = |action| write(&binding, action);
    let composition = write(Action::Begin(2, 1, "東京"))?.unwrap();
    let native = || -> Result<_> {
        let (mut start, mut length) = (0, 0);
        unsafe {
            composition
                .GetRange()?
                .cast::<ITfRangeACP>()?
                .GetExtent(&mut start, &mut length)?;
        }
        Ok(start as usize..(start + length) as usize)
    };
    assert!(matches!(store.take_composition_events().as_slice(), [Changed(s)] if s == "東"));
    write(Action::Narrow(composition.clone()))?;
    assert_eq!(native()?, 3..4);
    assert_eq!(store.composition(), Some(3..4));
    for (start, length, replacement) in [(0, 2, "🎨"), (2, 1, "西"), (4, 1, "abc"), (6, 1, "d")]
    {
        write(Action::Select(start, length))?;
        store.insert(replacement)?;
        assert_eq!(native()?, 3..4);
        assert_eq!(store.composition(), Some(3..4));
        assert!(store.take_composition_events().is_empty());
        draw(hwnd, &line, &store)?;
    }
    // Windows keeps 3..4 even when 3 falls between the halves of an emoji.
    for (replacement, visible, expected) in [
        ("外駅x", 3..4, "駅"),
        ("🦊x", 4..4, ""),
        ("西京a", 3..4, "京"),
    ] {
        write(Action::Select(2, 3))?;
        store.insert(replacement)?;
        assert_eq!(native()?, 3..4);
        assert_eq!(store.composition(), Some(visible));
        assert!(
            matches!(store.take_composition_events().as_slice(), [Changed(s)] if s == expected)
        );
        draw(hwnd, &line, &store)?;
    }
    let (glyph, clipped, hit) = query(&binding, 3)?;
    assert_eq!((clipped, hit), (false, Some(3)));
    let mut origin = POINT {
        x: glyph.left,
        y: glyph.bottom - 1,
    };
    unsafe {
        ScreenToClient(hwnd, &mut origin).ok()?;
    }
    store.clear_caret()?;
    let width = RECTANGLE.right - RECTANGLE.left;
    let marked = pixels_across(hwnd, RECTANGLE, width)?;
    write(Action::End(composition))?;
    draw(hwnd, &line, &store)?;
    store.clear_caret()?;
    let committed = pixels_across(hwnd, RECTANGLE, width)?;
    let mut changed = 0;
    for (n, (before, after)) in marked.iter().zip(committed).enumerate() {
        if *before != after {
            let x = RECTANGLE.left + n as i32 % width;
            let y = RECTANGLE.top + n as i32 / width;
            assert_eq!(y, origin.y);
            assert!((origin.x..origin.x + glyph.right - glyph.left).contains(&x));
            changed += 1;
        }
    }
    assert!(changed > 0);
    assert!(matches!(store.take_composition_events().as_slice(), [Finalized(s)] if s == "京"));
    assert!(store.value()?.starts_with("🎨西京abd!"));
    assert!(store.undo()?);
    assert_eq!(store.value()?, text);
    assert!(!store.undo()?);
    Ok(())
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_unchanged_service_text_moves_the_caret() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = "🦊京\n🦊京\n".to_owned() + &"Latin עברית كتب ".repeat(2048);
    let (store, binding, line) = shown(hwnd, &text)?;
    binding.character(u16::from(b'W'))?;
    write(&binding, Action::Reassert)?;
    assert_eq!(store.selection(), 4..4);
    assert_eq!(store.take_edits().len(), 1);
    binding.character(u16::from(b'X'))?;
    assert!(store.value()?.starts_with("🦊W京X"));
    assert!(store.undo()?);
    assert!(store.value()?.starts_with("🦊W京\n"));
    draw(hwnd, &line, &store)?;
    assert_eq!(store.painted_selection(), Some((4..4, 4)));

    // The next Down must use the new caret, even after a vertical move.
    store.navigate(Motion::LineStart, false)?;
    store.navigate(Motion::Down, false)?;
    assert_eq!(store.selection(), 5..5);
    write(&binding, Action::Reassert)?;
    assert_eq!(store.history_steps(), (true, true));
    store.navigate(Motion::Down, false)?;
    assert_eq!(store.selection(), 8..8);
    assert!(store.undo()?);
    assert_eq!(store.value()?, text);
    assert!(!store.undo()?);
    Ok(())
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_conversion_replaces_the_end_or_twenty_wrapped_rows() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    for dpi in [96, 120, 144, 192] {
        for (back, word) in [(0, "Hello"), (0, "東京"), (20, "בית"), (20, "東京")] {
            let text = "Latin עברית كتب ".repeat(512) + "draft";
            let end = text.encode_utf16().count();
            let mut doc = Document::new(FIELD, 1, &text).unwrap();
            doc.select(end..end).unwrap();
            let store = Store::multiline(hwnd, doc);
            store.enable_history();
            let binding = Binding::focus(&store)?;
            let line = Line::interactive(hwnd)?;
            let paint = || draw_at(hwnd, &line, &store, RECTANGLE, dpi);
            paint()?;
            for unit in " words".encode_utf16() {
                binding.character(unit)?;
                paint()?;
            }
            let text = text + " words";
            let end = text.encode_utf16().count();
            let at = if back == 0 {
                end - 3
            } else {
                let (at, moved) = store.span_lines(end, -back, false)?;
                assert_eq!(moved, -back);
                at
            };
            let (start, count) = (at as i32, (end - at) as i32);
            write(&binding, Action::Select(start, count))?;
            paint()?;
            assert_eq!(store.selection(), at..end);
            let original = store.selected_text()?;
            let comp = write(&binding, Action::Begin(start, count, word))?.unwrap();
            let n = word.encode_utf16().count();
            assert_eq!(store.composition(), Some(at..at + n));
            assert!(!store.undo()?);
            let expected = text.strip_suffix(&original).unwrap().to_owned() + word;
            let check = || -> Result<_> {
                paint()?;
                assert_eq!(store.value()?, expected);
                let hit = query(&binding, start)?;
                assert!(!hit.1);
                assert_eq!(hit.2, Some(start));
                store.clear_caret()?;
                let ink = pixels_across(hwnd, RECTANGLE, RECTANGLE.right - RECTANGLE.left)?;
                let bounds = store.span_rects(at..at + n)?;
                assert!(!bounds.is_empty());
                Ok((hit, ink, bounds, store.selection()))
            };
            let marked = check()?;
            write(&binding, Action::End(comp))?;
            assert!(!store.is_composing());
            let committed = check()?;
            assert_eq!(marked.0, committed.0);
            assert_eq!(marked.2, committed.2);
            assert!(marked.1 != committed.1, "missing underline");
            assert!(store.undo()?);
            paint()?;
            assert_eq!(store.value()?, text);
            assert_eq!(store.selected_text()?, original);
            assert_eq!(store.selection(), at..end);
            assert!(store.redo()?);
            let redone = check()?;
            assert!(redone == committed, "redo changed the committed view");
        }
    }
    Ok(())
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_rejected_composition_preserves_a_wrapped_selection() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = "Latin עברית كتب ".repeat(512) + "draft";
    for dpi in [96, 120, 144, 192] {
        reject(hwnd, &text, dpi, FieldView::Wrapped)?;
    }
    reject(hwnd, &text, 96, FieldView::PendingLayout)
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_rejected_composition_preserves_horizontal_scroll() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = "Subject line ".repeat(60) + "a long draft";
    for dpi in [96, 120, 144, 192] {
        for count in [104, 12] {
            reject(hwnd, &text, dpi, FieldView::SingleLine(count))?;
        }
    }
    Ok(())
}

enum FieldView {
    Wrapped,
    PendingLayout,
    SingleLine(usize),
}

fn reject(hwnd: HWND, text: &str, dpi: u32, view: FieldView) -> Result<()> {
    let end = text.encode_utf16().count();
    let mut doc = Document::new(FIELD, 1, text).unwrap();
    doc.select(end..end).unwrap();
    let store = match view {
        FieldView::SingleLine(_) => Store::new(hwnd, doc),
        _ => Store::multiline(hwnd, doc),
    };
    store.enable_history();
    let binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    let draw = || draw_at(hwnd, &line, &store, RECTANGLE, dpi);
    draw()?;
    store.insert("Z")?;
    assert!(store.undo()?);
    assert_eq!(store.take_edits().len(), 2);
    store.set_limit(end);
    draw()?;

    // Move the active end away from the edge of the field.
    let (at, motion) = match view {
        FieldView::SingleLine(count) => (end - count, Motion::Right),
        _ => {
            let (at, steps) = store.span_lines(end, -20, false)?;
            assert_eq!(steps, -20);
            (at, Motion::Down)
        }
    };
    write(&binding, Action::Select(at as i32, (end - at) as i32))?;
    draw()?;
    store.navigate(motion, true)?;
    draw()?;
    let selected = store.selection();
    let start = selected.start;
    assert!(start > at && selected.end == end);
    let snapshot = || -> Result<_> {
        assert!(store.value()? == text);
        assert_eq!(store.painted_selection(), Some((selected.clone(), start)));
        let ranges = store.visible_spans()?;
        let bounds = store.span_rects(selected.clone())?;
        let hit = query(&binding, start as i32)?;
        assert!(!bounds.is_empty() && !hit.1);
        let ink = pixels_across(hwnd, RECTANGLE, RECTANGLE.right - RECTANGLE.left)?;
        Ok((ranges, bounds, hit, ink))
    };
    let before = snapshot()?;
    if let FieldView::SingleLine(count) = view {
        let last = before.0.last().unwrap().end;
        assert_eq!(last < end, count == 104, "selection width at {dpi} DPI");
    }
    let comp = write(
        &binding,
        Action::Begin(start as i32, selected.len() as i32, "東京"),
    )?
    .unwrap();
    draw()?;
    let word = "東京🦊".repeat(selected.len() / 4 + 1);
    let length = word.encode_utf16().count();
    write(&binding, Action::Convert(comp.clone(), word))?;
    if matches!(view, FieldView::PendingLayout) {
        wait_for_reply(hwnd, &line, &store)?;
        assert!(store.painted_selection().is_none());
    } else {
        draw()?;
    }
    assert_eq!(store.composition(), Some(start..start + length));
    assert!(!store.undo()?);
    write(&binding, Action::Commit(comp))?;
    assert!(!store.is_composing());
    assert_eq!(store.selection(), selected);
    assert_eq!(store.history_steps(), (false, true));
    let edits = store.take_edits();
    assert_eq!(edits.len(), 3);
    let correction = &edits[2];
    assert!(!correction.composing);
    assert_eq!(correction.replaced, start..start + length);
    assert_eq!(correction.inserted, store.selected_text()?);
    draw()?;
    let after = snapshot()?;
    assert_eq!(before.0, after.0, "scroll changed at {dpi} DPI");
    assert_eq!(before.1, after.1);
    assert_eq!(before.2, after.2);
    assert!(before.3 == after.3, "changed pixels at {dpi} DPI");
    store.set_limit(end + 1);
    assert!(store.redo()?);
    assert!(store.value()? == format!("{text}Z"));
    Ok(())
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_candidate_changes_use_only_the_spare_layout() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    for (copies, prior) in [(4096, false), (512, false), (512, true)] {
        let text = "Latin עברית كتب ".repeat(copies);
        let (store, binding, line) = shown(hwnd, &text)?;
        let paint = || draw(hwnd, &line, &store);
        let snapshot = || -> Result<_> {
            let hit = query(&binding, 2)?;
            assert!(!hit.1 && hit.2 == Some(2));
            store.clear_caret()?;
            let pixels = pixels_across(hwnd, RECTANGLE, 406)?;
            Ok((
                store.painted_selection(),
                hit,
                store.span_rects(2..4)?,
                pixels,
            ))
        };
        let first = snapshot()?;
        if prior {
            store.insert("P")?;
            assert_eq!(paint()?, 1);
        }
        write(&binding, Action::Select(2, 2))?;
        paint()?;
        let original = snapshot()?;
        let comp = write(&binding, Action::Begin(2, 2, "冬季"))?.unwrap();
        assert_eq!(paint()?, 1);
        let winter = snapshot()?;
        let convert = |word: &str, layouts| -> Result<_> {
            write(&binding, Action::Convert(comp.clone(), word.into()))?;
            assert_eq!(paint()?, layouts, "{word}, copies={copies}, prior={prior}");
            let end = 2 + word.encode_utf16().count();
            assert_eq!(store.composition(), Some(2..end));
            assert!(store
                .span_text(2..end, -1)?
                .into_iter()
                .eq(word.encode_utf16()));
            assert_eq!(store.selection(), end..end);
            snapshot()
        };
        let registry = convert("登記", 1)?;
        assert!(winter.3 != registry.3);
        // Two 65,536-unit views fit exactly. An earlier Undo takes priority.
        let miss = usize::from(prior);
        assert!(convert("冬季", miss)? == winter);
        assert!(convert("登記", miss)? == registry);
        let kana = convert("とうき", 1)?;
        assert!(convert("登記", miss)? == registry);
        assert!(convert("とうき", usize::from(prior || copies == 4096))? == kana);
        assert!(convert("登記", miss)? == registry);
        assert!(!store.undo()?);
        write(&binding, Action::End(comp))?;
        assert_eq!(paint()?, 0);
        let committed = snapshot()?;
        assert!(committed.3 != registry.3);
        if copies == 512 && !prior {
            // The previous candidate belongs only to the composition that ended.
            store.set_limit(text.encode_utf16().count());
            let next = write(&binding, Action::Begin(2, 2, "とうき"))?.unwrap();
            assert_eq!(paint()?, 1, "kept an uncommitted candidate");
            write(&binding, Action::End(next))?;
            assert_eq!(paint()?, 0);
            assert!(snapshot()? == committed);
        }
        assert!(store.undo()?);
        assert_eq!(paint()?, 0);
        assert!(snapshot()? == original);
        if prior {
            assert!(store.undo()?);
            assert_eq!(paint()?, 0);
            assert!(snapshot()? == first);
        }
    }
    Ok(())
}
