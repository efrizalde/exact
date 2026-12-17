#![cfg(windows)]
//! Exercise the Windows picker on an exclusive en-US test desktop.
#[path = "field/desktop.rs"]
mod desktop;
use desktop::*;
use exact_windows_editor::{
    tsf::{Binding, Line, Motion, Store},
    Document, Field,
};
use std::time::{Duration, Instant};
use windows::{
    core::Result,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{Com::*, Variant::VARIANT},
        UI::{Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

enum Step<T> {
    Waiting,
    Ready,
    Invoke(T),
}

fn advance<T>(step: Result<Step<T>>, invoke: impl FnOnce(T) -> Result<()>) -> Result<bool> {
    // The picker can replace a result between two property reads. Once
    // Invoke starts, even a stale-element error can follow a real edit.
    match step {
        Err(e) if e.code().0 as u32 == UIA_E_ELEMENTNOTAVAILABLE => Ok(false),
        Err(e) => Err(e),
        Ok(Step::Waiting) => Ok(false),
        Ok(Step::Ready) => Ok(true),
        Ok(Step::Invoke(item)) => invoke(item).map(|()| true),
    }
}

#[test]
fn seeded_disappearing_picker_item_cannot_repeat_an_invocation() {
    let gone = windows::core::HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32);
    let mut calls = 0;
    let mut invoke = |()| {
        calls += 1;
        Err(gone.into())
    };
    assert!(!advance(Err(gone.into()), &mut invoke).unwrap());
    assert_eq!(
        advance(Err(E_FAIL.into()), &mut invoke).unwrap_err().code(),
        E_FAIL
    );
    assert!(!advance(Ok(Step::Waiting), &mut invoke).unwrap());
    assert!(advance(Ok(Step::Ready), &mut invoke).unwrap());
    assert_eq!(
        advance(Ok(Step::Invoke(())), &mut invoke)
            .unwrap_err()
            .code(),
        gone
    );
    assert_eq!(calls, 1);
}

unsafe fn open(hwnd: HWND) {
    assert_eq!(GetForegroundWindow(), hwnd);
    assert_eq!(GetFocus(), hwnd);
    for key in [VK_MENU, VK_SHIFT, VK_CONTROL, VK_LWIN, VK_RWIN] {
        assert!(GetAsyncKeyState(key.0.into()) >= 0);
    }
    let key = |vk, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let keys = [
        key(VK_LWIN, KEYBD_EVENT_FLAGS(0)),
        key(VK_OEM_PERIOD, KEYBD_EVENT_FLAGS(0)),
        key(VK_OEM_PERIOD, KEYEVENTF_KEYUP),
        key(VK_LWIN, KEYEVENTF_KEYUP),
    ];
    assert_eq!(SendInput(&keys, size_of::<INPUT>() as i32), 4);
}

#[test]
#[ignore = "requires an exclusive unlocked en-US Windows 11 desktop with the emoji picker"]
fn windows_emoji_picker_replaces_a_selection() -> Result<()> {
    exercise(4)?;
    exercise(3)
}

unsafe fn picker(point: POINT) -> Option<HWND> {
    let frame = GetAncestor(WindowFromPoint(point), GA_ROOT);
    let mut name = [0; 64];
    let len = GetClassNameW(frame, &mut name) as usize;
    if !name[..len]
        .iter()
        .copied()
        .eq("ApplicationFrameWindow".encode_utf16())
    {
        return None;
    }
    let mut bounds = RECT::default();
    GetWindowRect(frame, &mut bounds).ok()?;
    if (bounds.left - point.x).abs() > 160
        || (bounds.top - point.y).abs() > 160
        || !(300..=550).contains(&(bounds.right - bounds.left))
        || !(300..=550).contains(&(bounds.bottom - bounds.top))
    {
        return None;
    }
    Some(frame)
}

unsafe fn visible_selection(
    hwnd: HWND,
    area: RECT,
    selection: RECT,
    before: &[COLORREF],
) -> Result<impl Fn() -> Result<bool>> {
    let mut origin = POINT {
        x: area.left,
        y: area.top,
    };
    ClientToScreen(hwnd, &mut origin).ok()?;
    let highlight = GetSysColor(COLOR_HIGHLIGHT);
    let ink: Vec<_> = before
        .iter()
        .enumerate()
        .filter(|(_, color)| color.0 == highlight)
        .map(|(i, _)| POINT {
            x: origin.x + i as i32 % 64,
            y: origin.y + i as i32 / 64,
        })
        .filter(|p| PtInRect(&selection, *p).as_bool())
        .step_by(9)
        .take(8)
        .collect();
    assert!(ink.len() >= 3);
    Ok(move || {
        let screen = GetDC(None);
        let visible = ink
            .iter()
            .all(|p| GetPixel(screen, p.x, p.y).0 == highlight);
        ReleaseDC(None, screen);
        Ok(visible)
    })
}

fn exercise(limit: usize) -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let field = Field {
        session: 1,
        generation: 2,
        node: 3,
    };
    let mut doc = Document::new(field, 1, "a_b").unwrap().with_limit(limit);
    doc.select(1..2).unwrap();
    let store = Store::new(hwnd, doc);
    store.enable_history();
    store.repaint_on_service_edit();
    let binding = Binding::focus(&store)?;
    let area = RECT {
        left: 16,
        top: 16,
        right: 464,
        bottom: 54,
    };
    let line = Line::new()?;
    line.paint(&store, area, 96)?;
    let before = pixels(hwnd, area);
    unsafe {
        let mut point = POINT { x: 80, y: 72 };
        ClientToScreen(hwnd, &mut point).ok()?;
        let press = |vk| {
            send(
                hwnd,
                KEYBDINPUT {
                    wVk: vk,
                    ..Default::default()
                },
            )
        };
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let controls = |kind: UIA_CONTROLTYPE_ID| {
            ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0))
        };
        let edit = controls(UIA_EditControlTypeId)?;
        let item = controls(UIA_ListItemControlTypeId)?;
        let panel = || {
            picker(point)
                .map(|frame| ui.ElementFromHandle(frame))
                .transpose()
        };
        let search = |root: &IUIAutomationElement, prefix: &str| -> Result<bool> {
            let inputs = root.FindAll(TreeScope_Descendants, &edit)?;
            if inputs.Length()? == 0 {
                return Ok(false);
            }
            let input = inputs.GetElement(0)?;
            if !input.CurrentHasKeyboardFocus()?.as_bool()
                || !input.CurrentIsEnabled()?.as_bool()
                || input.CurrentIsOffscreen()?.as_bool()
            {
                return Ok(false);
            }
            let value: IUIAutomationValuePattern = input.GetCurrentPatternAs(UIA_ValuePatternId)?;
            Ok(value.CurrentValue()? == prefix)
        };
        let invoke = |action: IUIAutomationInvokePattern| {
            assert_eq!(GetForegroundWindow(), hwnd);
            assert_eq!(GetFocus(), hwnd);
            action.Invoke()
        };
        let until = |event: &str,
                     observe: &dyn Fn() -> Result<Step<IUIAutomationInvokePattern>>|
         -> Result<()> {
            let deadline = Instant::now() + Duration::from_secs(6);
            loop {
                if Instant::now() >= deadline {
                    if picker(point).is_some()
                        && GetForegroundWindow() == hwnd
                        && GetFocus() == hwnd
                    {
                        press(VK_ESCAPE);
                    }
                    panic!("waiting for {event}");
                }
                let mut msg = MSG::default();
                if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if advance(observe(), invoke)? {
                        return Ok(());
                    }
                    MsgWaitForMultipleObjectsEx(None, 50, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                    continue;
                }
                let ours = msg.hwnd == hwnd;
                if ours && msg.message == WM_CHAR {
                    binding.character(msg.wParam.0 as u16)?;
                } else if ours && msg.message == WM_PAINT {
                    ValidateRect(Some(hwnd), None).ok()?;
                    line.paint(&store, area, 96)?;
                } else if !(ours
                    && matches!(msg.message, WM_KEYDOWN | WM_KEYUP)
                    && binding.key(msg.message == WM_KEYDOWN, msg.wParam, msg.lParam)?)
                {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        };

        let wait = |event: &str, ready: &dyn Fn() -> Result<bool>| {
            until(event, &|| {
                Ok(if ready()? { Step::Ready } else { Step::Waiting })
            })
        };
        // The shell can dismiss the picker during the initial window
        // animation even after the control receives keyboard focus.
        let visible = visible_selection(hwnd, area, store.selection_bounds()?, &before)?;
        wait("selection on the desktop", &visible)?;
        assert!(picker(point).is_none());
        open(hwnd);
        let find = |root: &IUIAutomationElement,
                    kind: &IUIAutomationCondition,
                    prefix: &str,
                    name: &str|
         -> Result<Option<IUIAutomationElement>> {
            let items = root.FindAll(TreeScope_Descendants, kind)?;
            for i in 0..items.Length()? {
                let e = items.GetElement(i)?;
                if e.CurrentAutomationId()?.to_string().starts_with(prefix)
                    && e.CurrentName()?.to_string().contains(name)
                    && !e.CurrentIsOffscreen()?.as_bool()
                    && e.CurrentIsEnabled()?.as_bool()
                {
                    return Ok(Some(e));
                }
            }
            Ok(None)
        };
        let action = |e: IUIAutomationElement| {
            e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                .map(Step::Invoke)
        };
        // Combined search can return a GIF with the same name as the emoji.
        let tab = "navigation-menu-item-container-emoji/";
        until("Emoji tab", &|| {
            let Some(root) = panel()? else {
                return Ok(Step::Waiting);
            };
            let Some(button) = find(&root, &item, tab, "")? else {
                return Ok(Step::Waiting);
            };
            if button.CurrentName()?.to_string().contains("Selected") {
                return Ok(Step::Ready);
            }
            action(button)
        })?;
        wait("Emoji search box", &|| {
            let Some(root) = panel()? else {
                return Ok(false);
            };
            Ok(find(&root, &item, tab, "Selected")?.is_some() && search(&root, "")?)
        })?;
        for (key, prefix) in [(VK_F, "f"), (VK_O, "fo"), (VK_X, "fox")] {
            press(key);
            wait(prefix, &|| {
                let Some(root) = panel()? else {
                    return Ok(false);
                };
                search(&root, prefix)
            })?;
        }

        let target = store.edit_target().unwrap();
        until("fox search result", &|| {
            let Some(root) = panel()? else {
                return Ok(Step::Waiting);
            };
            if !search(&root, "fox")? {
                return Ok(Step::Waiting);
            }
            let Some(fox) = find(&root, &item, "item-Emoji-", "🦊")? else {
                return Ok(Step::Waiting);
            };
            assert!(
                store.take_edits().is_empty(),
                "search escaped into the note"
            );
            action(fox)
        })?;
        wait("emoji commit", &|| {
            Ok(store.edit_target().is_some_and(|t| t != target))
        })?;
        let buttons = controls(UIA_ButtonControlTypeId)?;
        until("close button or dismissal", &|| {
            let Some(root) = panel()? else {
                return Ok(Step::Ready);
            };
            match find(&root, &buttons, "CloseButton", "")? {
                Some(close) => action(close),
                None => Ok(Step::Waiting),
            }
        })?;
        wait("picker dismissal", &|| Ok(picker(point).is_none()))?;
    }
    let edits = store.take_edits();
    assert_eq!(edits.len(), if limit == 4 { 1 } else { 2 });
    assert_eq!(edits[0].inserted, "🦊");
    assert_eq!(edits[0].replaced, 1..2);
    assert!(edits[0].composing);
    if limit == 3 {
        assert!(!edits[1].composing);
        assert_eq!(edits[1].replaced, 1..3);
        assert_eq!(edits[1].inserted, "_");
        assert_eq!(store.selection(), 1..2);
        assert!(pixels(hwnd, area) == before);
        assert!(!store.undo()?);
        return Ok(());
    }
    assert_eq!(store.selection(), 3..3);
    assert!(pixels(hwnd, area) != before);
    assert!(store.undo()?);
    assert_eq!(store.selection(), 1..2);
    assert!(store.redo()?);
    store.navigate(Motion::SelectAll, false)?;
    assert_eq!(store.selected_text()?, "a🦊b");
    Ok(())
}
