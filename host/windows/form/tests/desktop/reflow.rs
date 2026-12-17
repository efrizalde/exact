//! Compare keys sent during wrapping with the same keys on painted rows.
#[path = "../../../tests/desktop/isolated.rs"]
mod isolated;
use super::*;
use exact_windows_editor::tsf::Motion;
use std::time::Instant;
use windows::Win32::UI::Accessibility::*;

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_edit_keys_wait_for_wrapped_movement() -> Result<()> {
    run(include_str!("../../letter.contract"), Trial::Reflow)
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_read_only_permits_only_selection_and_copy() -> Result<()> {
    let source = include_str!("../../letter.contract").replace("input=edit", "readonly=true");
    run(&source, Trial::ReadOnly)
}

fn run(source: &str, trial: Trial<'_>) -> Result<()> {
    let _desktop = isolated::enter()?;
    let plan = contract::compile(source).unwrap();
    let plan = FormPlan::decode(&plan.encode()).unwrap();
    unsafe {
        exact_windows::with_window(Some(root), |hwnd| {
            check_form(HWND(hwnd), plan, trial).map_err(|e| e.to_string())
        })
        .unwrap();
        UnregisterClassW(w!("ExactField"), Some(GetModuleHandleW(None)?.into()))?;
    }
    Ok(())
}

unsafe fn press_key(
    window: &Window,
    note: &Control,
    key: VIRTUAL_KEY,
    ctrl: bool,
    shift: bool,
    count: isize,
) -> Result<()> {
    let hwnd = note.hwnd;
    let mut saved = [0; 256];
    GetKeyboardState(&mut saved)?;
    let mut keys = [0; 256];
    if ctrl {
        keys[VK_CONTROL.0 as usize] = 0x80;
    }
    if shift {
        keys[VK_SHIFT.0 as usize] = 0x80;
    }
    SetKeyboardState(&keys)?;
    let result = note.key(
        window,
        &MSG {
            hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM(key.0 as usize),
            lParam: LPARAM(count),
            ..Default::default()
        },
    );
    SetKeyboardState(&saved)?;
    assert!(result?);
    Ok(())
}

pub(super) unsafe fn check_read_only(window: &Window, events: &Receiver<Event>) -> Result<()> {
    let fields = &window.children().fields;
    let note = &fields[1];
    window.activate(0);
    window.tab(Some(fields[0].hwnd), false)?;
    // The private desktop never becomes the input desktop. Its thread
    // can still hold focus and a selection in either field.
    let background = |field: &Control| -> Result<()> {
        assert_eq!(GetFocus(), field.hwnd);
        assert_ne!(GetForegroundWindow(), window.hwnd);
        let provider = field.automation();
        let focused = bool::try_from(&provider.GetPropertyValue(UIA_HasKeyboardFocusPropertyId)?)?;
        let text: ITextProvider2 = provider.GetPatternProvider(UIA_TextPattern2Id)?.cast()?;
        let mut active = Default::default();
        let caret = text.GetCaretRange(&mut active)?;
        assert_eq!((focused, active.as_bool()), (false, false));
        assert!(caret.GetText(-1)?.is_empty());
        let prefix = text.DocumentRange()?;
        prefix.MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            &caret,
            TextPatternRangeEndpoint_Start,
        )?;
        assert_eq!(prefix.GetText(-1)?.len(), field.store().caret_offset());
        Ok(())
    };
    let press = |key| press_key(window, note, key, false, false, 1);
    let selected = |expected| -> Result<()> {
        let mut copied = None;
        note.transfer_with(window, WM_COPY, |store| {
            copied = Some(store.selected_text()?);
            Ok(None)
        })?;
        assert_eq!(copied.as_deref(), Some(expected));
        Ok(())
    };
    press_key(window, note, VK_A, true, false, 1)?;
    background(note)?;
    selected("A walk by the river?")?;
    note.menu_with(window, LPARAM(-1), |menu, _| {
        let enabled = |id| GetMenuState(menu, id, MF_BYCOMMAND) & (MF_GRAYED | MF_DISABLED).0 == 0;
        assert!(enabled(WM_COPY));
        assert!(!enabled(WM_CUT) && !enabled(WM_CLEAR) && !enabled(WM_PASTE));
        WM_CUT
    })?;
    for command in [WM_CUT, WM_PASTE, WM_CLEAR] {
        note.transfer_with(window, command, |_| panic!("unexpected clipboard access"))?;
    }
    note.handle(window, WM_CHAR, WPARAM(65), LPARAM(1))?;
    note.handle(window, WM_UNICHAR, WPARAM(0x1f98a), LPARAM(1))?;
    for key in [VK_DELETE, VK_BACK, VK_RETURN] {
        press(key)?;
    }
    assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 0);
    selected("A walk by the river?")?;
    press(VK_LEFT)?;
    selected("")?;
    assert!(events
        .try_iter()
        .all(|event| matches!(event, Event::Paint(_))));
    press(VK_TAB)?;
    background(&fields[0])?;
    fields[0].handle(window, WM_CHAR, WPARAM(66), LPARAM(1))?;
    assert!(events
        .try_iter()
        .any(|event| matches!(event, Event::Edit(e) if e.inserted == "B")));
    Ok(())
}

pub(super) unsafe fn check(
    window: &Window,
    form: &mut Form,
    events: &Receiver<Event>,
) -> Result<()> {
    // A pending paint anywhere on this thread would keep the wait for
    // the editor's next layout awake.
    UpdateWindow(window.hwnd).ok()?;
    for field in &window.children().fields {
        UpdateWindow(field.hwnd).ok()?;
    }
    window.activate(1);
    let note = &window.children().fields[1];
    let hwnd = note.hwnd;
    assert_eq!(GetFocus(), hwnd);
    let press = |key, ctrl, count| press_key(window, note, key, ctrl, false, count);
    let edits = || {
        events.try_iter().filter_map(|event| match event {
            Event::Edit(edit) => Some(edit),
            Event::Paint(_) => None,
            _ => panic!("unexpected form action"),
        })
    };
    let drain = |form: &mut Form, first: Option<Edit>| {
        let mut changes = Vec::new();
        for edit in first.into_iter().chain(edits()) {
            changes.push((edit.replaced.clone(), edit.inserted.clone()));
            form.edit(edit).unwrap();
        }
        changes
    };
    let paste = |form: &mut Form, text: &str| -> Result<()> {
        note.transfer_with(window, WM_PASTE, |store| {
            store.navigate(Motion::SelectAll, false)?;
            Ok(None)
        })?;
        note.transfer_with(window, WM_PASTE, |_| Ok(Some(text.to_owned())))?;
        assert_eq!(drain(form, None).len(), 1);
        Ok(())
    };
    let long = "Latin עברית كتب ".repeat(4096);
    let expected = long.encode_utf16().count();
    let mut late = Vec::new();
    for tail in [" ", "🦊", "👩‍🚒", "e\u{301}", "🇬🇧"] {
        let text = format!("{long}{tail}");
        let start = Instant::now();
        paste(form, &text)?;
        press(VK_LEFT, false, 1)?;
        note.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
        let first = edits().next();
        if first.is_none() {
            late.push(tail);
        }
        let placed = settle(hwnd)?;
        GdiFlush().ok()?;
        println!(
            "{expected} units before {tail}, through flush {:?}",
            start.elapsed()
        );
        assert_eq!(drain(form, first), [(expected..expected, "X".into())]);
        assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
        settle(hwnd)?;
        assert_eq!(drain(form, None), [(expected..expected + 1, String::new())]);
        press(VK_END, true, 1)?;
        press(VK_LEFT, false, 1)?;
        note.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
        assert_eq!(settle(hwnd)?, placed);
        assert_eq!(drain(form, None), [(expected..expected, "X".into())]);
    }
    assert!(late.is_empty(), "Left waited for layout before {late:?}");

    let mut early = Vec::new();
    let mut times = Vec::new();
    for (index, (key, ctrl)) in [
        (VK_BACK, false),
        (VK_DELETE, false),
        (VK_RETURN, false),
        (VK_BACK, true),
        (VK_DELETE, true),
    ]
    .into_iter()
    .enumerate()
    {
        let text = format!(
            "{index} {}{}",
            "Latin עברית كتب ".repeat(4096),
            "alpha beta ".repeat(30)
        );
        paste(form, &text)?;
        let mut reference = None;
        for queued in [true, false] {
            if !queued {
                press(VK_END, true, 1)?;
                settle(hwnd)?;
            }
            press(VK_UP, false, 1)?;
            press(VK_HOME, false, 1)?;
            let before = (!queued).then(|| caret(hwnd).unwrap());
            let start = Instant::now();
            press(key, ctrl, 2)?;
            let dispatch = start.elapsed();
            // Keep engine work outside both timings, even on a failing build.
            let first = edits().next();
            if queued && first.is_some() {
                early.push((key, ctrl));
            }
            if !queued {
                settle(hwnd)?;
            }
            for unit in "🦊".encode_utf16() {
                note.handle(window, WM_CHAR, WPARAM(unit as usize), LPARAM(1))?;
            }
            let after = settle(hwnd)?;
            GdiFlush().ok()?;
            times.push((key, ctrl, queued, dispatch, start.elapsed()));
            let changes = drain(form, first);
            assert_eq!(changes.len(), 2);
            let (at, inserted) = &changes[0];
            if key == VK_RETURN {
                assert!(at.is_empty());
                assert_eq!(inserted, "\n\n");
            } else {
                assert!(inserted.is_empty());
                assert!(if ctrl { at.len() > 2 } else { at.len() == 2 });
            }
            assert_eq!(changes[1].1, "🦊");
            let point = at.start + inserted.len();
            assert_eq!(changes[1].0, point..point);

            for _ in 0..2 {
                assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
                settle(hwnd)?;
                assert_eq!(drain(form, None).len(), 1);
            }
            let restored = caret(hwnd)?;
            note.transfer_with(window, WM_PASTE, |store| {
                assert!(store.value()? == text);
                Ok(None)
            })?;
            if let Some(before) = before {
                assert_eq!(before, restored);
            }
            let result = (changes, after, restored);
            if queued {
                reference = Some(result);
            } else {
                assert_eq!(reference, Some(result));
            }
        }
    }
    for (key, ctrl, queued, dispatch, total) in times {
        println!(
            "{key:?} ctrl={ctrl} queued={queued} dispatch {dispatch:?}, through flush {total:?}"
        );
    }
    assert!(early.is_empty(), "shaped during key dispatch {early:?}");

    let text = format!("{long}{}", "alpha beta ".repeat(30));
    paste(form, &text)?;
    let mut reference = None;
    for queued in [true, false] {
        if !queued {
            press(VK_END, true, 1)?;
            settle(hwnd)?;
        }
        press(VK_UP, false, 1)?;
        press(VK_HOME, false, 1)?;
        press(VK_BACK, true, 2)?;
        let start = Instant::now();
        press(VK_Z, true, 1)?;
        press(VK_Y, true, 1)?;
        press(VK_Z, true, 1)?;
        press_key(window, note, VK_Z, true, true, 1)?;
        let dispatch = start.elapsed();
        if queued {
            assert!(edits().next().is_none(), "history forced pending rows");
        }
        let placed = settle(hwnd)?;
        GdiFlush().ok()?;
        println!(
            "history queued={queued} dispatch {dispatch:?}, through flush {:?}",
            start.elapsed()
        );
        let changes = drain(form, None);
        let [delete, undo, redo, again, shifted] = changes.as_slice() else {
            panic!("history lost a change");
        };
        assert!(delete.0.len() > 2 && delete.1.is_empty());
        assert_eq!(undo.0, delete.0.start..delete.0.start);
        let units = text.encode_utf16().collect::<Vec<_>>();
        assert_eq!(
            undo.1,
            String::from_utf16(&units[delete.0.clone()]).unwrap()
        );
        assert_eq!(delete, redo);
        assert_eq!(undo, again);
        assert_eq!(redo, shifted);
        assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
        let restored = settle(hwnd)?;
        assert_eq!(drain(form, None), std::slice::from_ref(undo));
        let result = (changes, placed, restored);
        if queued {
            reference = Some(result);
        } else {
            assert_eq!(reference, Some(result));
        }
    }

    // A synchronous Undo must see the result of the queued Redo.
    paste(form, &"A".repeat(16384))?;
    press(VK_HOME, false, 1)?;
    press(VK_BACK, false, 1)?;
    press(VK_Z, true, 2)?;
    press(VK_Y, true, 2)?;
    assert!(edits().next().is_none());
    assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    let changes = drain(form, None);
    assert_eq!(changes.len(), 4);
    assert_eq!(changes[0], changes[2]);
    assert_eq!(changes[1], changes[3]);
    assert_eq!(changes[3].1, "A");
    settle(hwnd)?;

    // Tab must finish the old field's queue before handing off focus.
    paste(form, &"W".repeat(16384))?;
    press(VK_UP, false, 1)?;
    press(VK_HOME, false, 1)?;
    press(VK_DELETE, false, 3)?;
    press(VK_RETURN, false, 1)?;
    assert!(drain(form, None).is_empty());
    press(VK_TAB, false, 1)?;
    assert_eq!(GetFocus(), window.children().fields[0].hwnd);
    let changes = drain(form, None);
    let [(deleted, empty), (inserted, newline)] = &changes[..] else {
        panic!("lost edits during focus transfer");
    };
    assert!(deleted.len() == 3 && empty.is_empty());
    assert_eq!(*inserted, deleted.start..deleted.start);
    assert_eq!(newline, "\n");

    // A refused line break must still reveal the pending Home.
    window.activate(1);
    press(VK_HOME, true, 1)?;
    let left = settle(hwnd)?.left;
    paste(form, &"M".repeat(16384))?;
    note.set_limit(Some(16384));
    press(VK_HOME, false, 1)?;
    press(VK_RETURN, false, 2)?;
    assert_eq!(settle(hwnd)?.left, left);
    assert!(drain(form, None).is_empty());

    // Intercept the notification during movement or after X. Call
    // the live provider at that point, before the next queued key.
    note.set_limit(None);
    let manager: ITfThreadMgr = CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
    manager.Activate()?;
    let replay = |field: &Control, reply, mask| -> Result<()> {
        let document = manager.GetFocus()?;
        let context = document.GetTop()?;
        let text = field.store().to_interface::<ITextStoreACP>();
        document.Pop(TF_POPF_ALL)?;
        let service = windows_core::ComObject::new(Listener {
            text: text.clone(),
            provider: field.automation(),
            reply,
            fired: Cell::new(false),
        });
        let sink = service.to_interface::<ITextStoreACPSink>();
        text.AdviseSink(&ITextStoreACPSink::IID, &sink, mask)?;
        let wait = || -> Result<()> {
            if !matches!(reply, Reply::SelectAll) {
                return settle(field.hwnd).map(|_| ());
            }
            // A nonempty selection hides the system caret.
            let start = Instant::now();
            while !service.fired.get() || field.store().painted_selection().is_none() {
                assert!(start.elapsed().as_secs() < 10, "missing painted selection");
                paint(field.hwnd)?;
            }
            Ok(())
        };
        let placed = wait();
        text.UnadviseSink(&sink)?;
        document.Push(&context)?;
        manager.SetFocus(&document)?;
        placed?;
        assert!(service.fired.get());
        Ok(())
    };
    let store = note.store();
    for (sample, reply, mask, key, expected) in [
        ("B", Reply::Move, TS_AS_SEL_CHANGE, None, ""),
        ("C", Reply::Move, TS_AS_TEXT_CHANGE, None, "X"),
        ("D", Reply::Read, TS_AS_SEL_CHANGE, None, "XZ"),
        ("E", Reply::Repeat, TS_AS_SEL_CHANGE, None, "XZ"),
        ("F", Reply::Move, TS_AS_TEXT_CHANGE, Some(VK_DELETE), "X"),
        ("G", Reply::Move, TS_AS_TEXT_CHANGE, Some(VK_Z), "X"),
        ("H", Reply::Start, TS_AS_SEL_CHANGE, None, ""),
        ("I", Reply::SelectAll, TS_AS_SEL_CHANGE, None, ""),
        (
            "J",
            Reply::SelectAll,
            TS_AS_TEXT_CHANGE,
            Some(VK_DELETE),
            "X",
        ),
        ("K", Reply::SelectCaret, TS_AS_TEXT_CHANGE, None, "XZ"),
    ] {
        paste(form, &sample.repeat(16384))?;
        press(VK_HOME, false, 1)?;
        note.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
        if let Some(key) = key {
            press(key, key == VK_Z, 1)?;
        } else {
            note.handle(window, WM_CHAR, WPARAM(b'Z' as usize), LPARAM(1))?;
        }
        assert!(edits().next().is_none());
        replay(note, reply, mask)?;
        let delivered = drain(form, None);
        assert_eq!(delivered.len(), expected.len(), "splices for {sample}");
        let typed: String = delivered.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(typed, expected, "queued text for {sample}");
        let target = match reply {
            Reply::SelectAll => 0..16384 + expected.len(),
            Reply::Move => 1..1,
            _ => continue,
        };
        assert_eq!(store.selection(), target);
        note.handle(window, WM_CHAR, WPARAM(b'Y' as usize), LPARAM(1))?;
        assert_eq!(drain(form, None), [(target, "Y".to_owned())]);
    }

    // A single line also queues a visual Left at an uncertain bidi boundary.
    window.activate(0);
    let subject = &window.children().fields[0];
    subject.set_limit(None);
    for reply in [Reply::Replace, Reply::Invalid] {
        let text = "Latin עברית كتب ".repeat(1024) + &"!".repeat(65);
        let end = text.encode_utf16().count();
        subject.transfer_with(window, WM_PASTE, |store| {
            store.navigate(Motion::SelectAll, false)?;
            Ok(None)
        })?;
        subject.transfer_with(window, WM_PASTE, |_| Ok(Some(text)))?;
        assert_eq!(drain(form, None).len(), 1);
        press_key(window, subject, VK_LEFT, false, false, 1)?;
        for unit in b"XZ" {
            subject.handle(window, WM_CHAR, WPARAM(*unit as usize), LPARAM(1))?;
        }
        assert!(edits().next().is_none());
        replay(subject, reply, TS_AS_TEXT_CHANGE)?;
        let expected = if matches!(reply, Reply::Replace) {
            (0..end + 1, "Trip".to_owned())
        } else {
            (end..end, "Z".to_owned())
        };
        assert_eq!(
            drain(form, None),
            [(end - 1..end - 1, "X".to_owned()), expected]
        );
    }
    manager.Deactivate()
}

#[derive(Clone, Copy)]
enum Reply {
    Read,
    Repeat,
    Move,
    Start,
    SelectAll,
    SelectCaret,
    Replace,
    Invalid,
}

#[implement(ITextStoreACPSink, Agile = false)]
struct Listener {
    text: ITextStoreACP,
    provider: IRawElementProviderSimple,
    reply: Reply,
    fired: Cell<bool>,
}

impl ITextStoreACPSink_Impl for Listener_Impl {
    fn OnLockGranted(&self, _: TEXT_STORE_LOCK_FLAGS) -> Result<()> {
        unsafe {
            let mut selection = [TS_SELECTION_ACP::default()];
            let mut count = 0;
            self.text
                .GetSelection(TS_DEFAULT_SELECTION, &mut selection, &mut count)?;
            if count != 1 {
                return Err(E_UNEXPECTED.into());
            }
            match self.reply {
                Reply::Read => return Ok(()),
                Reply::Repeat => (),
                Reply::Start => selection[0].style.ase = TS_AE_START,
                Reply::Move => {
                    selection[0].acpStart = 1;
                    selection[0].acpEnd = 1;
                }
                _ => return Err(E_UNEXPECTED.into()),
            }
            self.text.SetSelection(&selection)
        }
    }

    fn OnSelectionChange(&self) -> Result<()> {
        if self.fired.replace(true) {
            return Ok(());
        }
        // An automation client can call the provider while the store
        // is notifying its sink, outside a TSF write lock.
        unsafe {
            match self.reply {
                Reply::SelectAll | Reply::SelectCaret => {
                    let text: ITextProvider2 = self
                        .provider
                        .GetPatternProvider(UIA_TextPattern2Id)?
                        .cast()?;
                    let range = if matches!(self.reply, Reply::SelectAll) {
                        text.DocumentRange()?
                    } else {
                        text.GetCaretRange(&mut Default::default())?
                    };
                    range.Select()
                }
                Reply::Replace | Reply::Invalid => {
                    let value: IValueProvider = self
                        .provider
                        .GetPatternProvider(UIA_ValuePatternId)?
                        .cast()?;
                    if matches!(self.reply, Reply::Replace) {
                        return value.SetValue(w!("Trip"));
                    }
                    match value.SetValue(w!("one\ntwo")) {
                        Err(error) if error.code() == E_INVALIDARG => Ok(()),
                        _ => Err(E_UNEXPECTED.into()),
                    }
                }
                Reply::Read => self.text.RequestLock(TS_LF_SYNC | TS_LF_READ.0)?.ok(),
                _ => self.text.RequestLock(TS_LF_SYNC | TS_LF_READWRITE.0)?.ok(),
            }
        }
    }

    fn OnTextChange(&self, _: TEXT_STORE_TEXT_CHANGE_FLAGS, _: *const TS_TEXTCHANGE) -> Result<()> {
        self.OnSelectionChange()
    }
    fn OnLayoutChange(&self, _: TsLayoutCode, _: u32) -> Result<()> {
        Ok(())
    }
    fn OnStatusChange(&self, _: u32) -> Result<()> {
        Ok(())
    }
    fn OnAttrsChange(&self, _: i32, _: i32, _: u32, _: *const windows_core::GUID) -> Result<()> {
        Ok(())
    }
    fn OnStartEditTransaction(&self) -> Result<()> {
        Ok(())
    }
    fn OnEndEditTransaction(&self) -> Result<()> {
        Ok(())
    }
}
