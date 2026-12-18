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
    Begin,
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
            span.SetExtent(2, 1)?;
            let (start, length) = match &self.action {
                Action::Begin => {
                    let owner = self.context.cast::<ITfContextComposition>()?;
                    let sink: ITfCompositionSink = Sink.into();
                    self.started
                        .set(Some(owner.StartComposition(cookie, &range, &sink)?));
                    return range.SetText(cookie, 0, &text);
                }
                Action::Commit(composition) => {
                    composition.EndComposition(cookie)?;
                    (2, 2)
                }
                Action::Replace => {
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
            let composition = write(Action::Begin)?.unwrap();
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
            let rejected = write(Action::Begin)?.unwrap();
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
    let composition = write(Action::Begin)?.unwrap();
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
