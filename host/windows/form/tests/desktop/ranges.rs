//! Keep client ranges across real edits, scrolls and changes of focus.
use super::*;
use std::sync::mpsc;
use windows::Win32::System::Ole::{SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetUBound};
use windows_core::BOOL;

#[windows_core::implement(IUIAutomationEventHandler)]
pub(super) struct Events(pub(super) mpsc::Sender<UIA_EVENT_ID>);

impl IUIAutomationEventHandler_Impl for Events_Impl {
    fn HandleAutomationEvent(
        &self,
        _: windows_core::Ref<IUIAutomationElement>,
        id: UIA_EVENT_ID,
    ) -> Result<()> {
        let _ = self.0.send(id);
        Ok(())
    }
}

unsafe fn boxes(range: &IUIAutomationTextRange) -> Result<Vec<[f64; 4]>> {
    let array = range.GetBoundingRectangles()?;
    if array.is_null() {
        return Ok(Vec::new());
    }
    let last = SafeArrayGetUBound(array, 1)?;
    assert_eq!((last + 1) % 4, 0);
    let mut out = vec![[0.; 4]; ((last + 1) / 4) as usize];
    for (i, number) in out.iter_mut().flatten().enumerate() {
        SafeArrayGetElement(array, &(i as i32), std::ptr::from_mut(number).cast())?;
    }
    SafeArrayDestroy(array)?;
    Ok(out)
}

#[windows_core::implement(IUIAutomationEventHandler)]
struct Selection {
    thread: u32,
    sender: mpsc::Sender<Option<RECT>>,
}

fn focused_caret(thread: u32) -> Result<Option<RECT>> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(thread, &mut info)? };
    Ok((!info.hwndCaret.is_invalid() && info.hwndCaret == info.hwndFocus).then_some(info.rcCaret))
}

impl IUIAutomationEventHandler_Impl for Selection_Impl {
    fn HandleAutomationEvent(
        &self,
        _: windows_core::Ref<IUIAutomationElement>,
        _: UIA_EVENT_ID,
    ) -> Result<()> {
        // Calling back into the provider first could wait for the missing paint.
        let _ = self.sender.send(focused_caret(self.thread)?);
        Ok(())
    }
}

pub(super) unsafe fn jump(mut app: App, automation: &IUIAutomation) -> Result<()> {
    let (root, subject, message) = draft_fields(&app);
    press(root, subject, VK_TAB, 0);
    let thread = GetWindowThreadProcessId(message, None);
    until("first line caret", || {
        (focus(root) == Some(message)).then_some(())?;
        focused_caret(thread).ok()?
    });
    let field = automation.ElementFromHandle(message)?;
    let text: IUIAutomationTextPattern2 = field.GetCurrentPatternAs(UIA_TextPattern2Id)?;
    let full = text.DocumentRange()?;
    let last = full.FindText(&"Z".into(), true, false)?;
    assert!(boxes(&last)?.is_empty());
    let (sender, events) = mpsc::channel();
    let listener: IUIAutomationEventHandler = Selection { thread, sender }.into();
    let id = UIA_Text_TextSelectionChangedEventId;
    automation.AddAutomationEventHandler(id, &field, TreeScope_Element, None, &listener)?;
    let check = |suffix: &str| -> Result<()> {
        let caret = events
            .recv_timeout(Duration::from_secs(8))
            .expect("selection event");
        let caret = caret.expect("selection announced before the system caret was painted");
        assert_eq!(focused_caret(thread)?, Some(caret));

        let end = TextPatternRangeEndpoint_End;
        let selected = text.GetSelection()?.GetElement(0)?;
        assert_eq!(
            selected.CompareEndpoints(TextPatternRangeEndpoint_Start, &full, end)?,
            0
        );
        let visible = text.GetVisibleRanges()?.GetElement(0)?;
        assert_eq!(visible.CompareEndpoints(end, &full, end)?, 0);
        assert!(visible.GetText(-1)?.to_string().ends_with(suffix));
        assert!(!boxes(&last)?.is_empty());
        Ok(())
    };
    shortcut(root, message, &[VK_CONTROL, VK_END]);
    check("Z")?;
    press(root, message, VIRTUAL_KEY(0), 'X' as u16);
    check("ZX")?;
    shortcut(root, message, &[VK_CONTROL, VK_Z]);
    check("Z")?;
    automation.RemoveAutomationEventHandler(id, &field, &listener)?;
    PostMessageW(Some(root), WM_CLOSE, WPARAM(0), LPARAM(0))?;
    assert!(until("long draft exit", || app.0.try_wait().unwrap()).success());
    Ok(())
}

pub(super) unsafe fn draft(
    root: HWND,
    subject: HWND,
    message: HWND,
    automation: &IUIAutomation,
) -> Result<IUIAutomationTextRange> {
    let title = automation.ElementFromHandle(subject)?;
    let heading: IUIAutomationTextPattern = title.GetCurrentPatternAs(UIA_TextPatternId)?;
    let other = heading.DocumentRange()?;
    assert_eq!(other.GetText(-1)?.to_string(), "Weekend plans");
    press(root, subject, VK_TAB, 0);
    until("Message focus", || {
        (focus(root) == Some(message)).then_some(())
    });
    let field = automation.ElementFromHandle(message)?;
    assert_eq!(field.CurrentControlType()?, UIA_DocumentControlTypeId);
    assert!(field
        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        .is_err());
    let text: IUIAutomationTextPattern2 = field.GetCurrentPatternAs(UIA_TextPattern2Id)?;
    assert_eq!(
        text.SupportedTextSelection()?,
        SupportedTextSelection_Single
    );
    let full = text.DocumentRange()?;
    assert_eq!(full.GetText(-1)?.to_string(), "A walk by the river?");
    assert_eq!(
        full.GetEnclosingElement()?.CurrentName()?.to_string(),
        "Message"
    );
    let start = TextPatternRangeEndpoint_Start;
    let end = TextPatternRangeEndpoint_End;
    assert!(full.MoveEndpointByRange(start, &other, start).is_err());
    assert!(!bool::try_from(
        &full.GetAttributeValue(UIA_IsReadOnlyAttributeId)?
    )?);
    assert!(automation
        .CheckNotSupported(&full.GetAttributeValue(UIA_FontNameAttributeId)?)?
        .as_bool());
    assert!(full.FindText(&"missing".into(), false, false).is_err());
    let blocked = full.Clone()?;
    assert_eq!(blocked.Move(TextUnit_Character, -1)?, 0);
    assert!(blocked.Compare(&full)?.as_bool());
    let from = full.FindText(&"WALK".into(), false, true)?;
    let copy = from.Clone()?;
    assert!(copy.Compare(&from)?.as_bool());
    assert_eq!(copy.Move(TextUnit_Word, 1)?, 1);
    assert_eq!(copy.GetText(-1)?.to_string(), "by ");
    assert_eq!(from.GetText(-1)?.to_string(), "walk");
    assert_eq!(from.GetText(2)?.to_string(), "wa");
    let rects = boxes(&from)?;
    assert_eq!(rects.len(), 1);
    let [x, y, w, h] = rects[0];
    assert!(w > 1. && h > 1.);
    let hit = text.RangeFromPoint(POINT {
        x: x as i32 + 1,
        y: (y + h / 2.) as i32,
    })?;
    assert_eq!(hit.CompareEndpoints(start, &from, start)?, 0);
    assert!(hit.GetText(-1)?.is_empty());
    assert!(boxes(&hit)?.is_empty());
    hit.ExpandToEnclosingUnit(TextUnit_Character)?;
    assert_eq!(hit.GetText(-1)?.to_string(), "w");
    let (tx, rx) = mpsc::channel();
    let listener: IUIAutomationEventHandler = Events(tx).into();
    let selected = UIA_Text_TextSelectionChangedEventId;
    let edited = UIA_Text_TextChangedEventId;
    for id in [selected, edited] {
        automation.AddAutomationEventHandler(id, &field, TreeScope_Element, None, &listener)?;
    }
    let event = |id| {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("text event")
                == id
            {
                break;
            }
        }
    };
    from.Select()?;
    event(selected);
    let selection = text.GetSelection()?;
    assert_eq!(selection.Length()?, 1);
    assert!(selection.GetElement(0)?.Compare(&from)?.as_bool());
    assert!(from.AddToSelection().is_err());
    let mut active = BOOL::default();
    let caret = text.GetCaretRange(&mut active)?;
    assert!(active.as_bool());
    assert_eq!(caret.CompareEndpoints(start, &from, end)?, 0);
    press(root, message, VK_DELETE, 0);
    event(edited);
    assert_eq!(full.GetText(-1)?.to_string(), "A  by the river?");
    assert!(from.GetText(-1)?.is_empty());
    assert_eq!(copy.GetText(-1)?.to_string(), "by ");
    shortcut(root, message, &[VK_CONTROL, VK_Z]);
    event(edited);
    for id in [selected, edited] {
        automation.RemoveAutomationEventHandler(id, &field, &listener)?;
    }
    assert_eq!(full.GetText(-1)?.to_string(), "A walk by the river?");
    assert_eq!(copy.GetText(-1)?.to_string(), "by ");
    full.Select()?;
    let type_text = |s: &str| {
        for u in s.encode_utf16() {
            press(root, message, VIRTUAL_KEY(0), u)
        }
    };
    type_text("🦊e\u{301}");
    for _ in 0..16 {
        press(root, message, VK_RETURN, 0);
        type_text("row");
    }
    let expected = format!("🦊e\u{301}{}", "\nrow".repeat(16));
    until("typed document", || {
        (full.GetText(-1).ok()? == expected.as_str()).then_some(())
    });
    assert!(full.GetText(1)?.is_empty());
    let first = full.Clone()?;
    first.ExpandToEnclosingUnit(TextUnit_Character)?;
    assert_eq!(first.GetText(-1)?.to_string(), "🦊");
    let accent = first.Clone()?;
    assert_eq!(accent.Move(TextUnit_Character, 1)?, 1);
    assert_eq!(accent.GetText(-1)?.to_string(), "e\u{301}");
    assert_eq!(
        accent.MoveEndpointByUnit(start, TextUnit_Character, -1)?,
        -1
    );
    assert_eq!(accent.GetText(-1)?.to_string(), "🦊e\u{301}");
    let last = full.FindText(&"row".into(), true, false)?;
    assert_eq!(last.CompareEndpoints(end, &full, end)?, 0);
    until("last row painted", || {
        (!boxes(&last).ok()?.is_empty()).then_some(())
    });
    assert!(boxes(&first)?.is_empty());
    let ranges = text.GetVisibleRanges()?;
    assert_eq!(ranges.Length()?, 1);
    assert!(!ranges
        .GetElement(0)?
        .GetText(-1)?
        .to_string()
        .contains('🦊'));
    first.ScrollIntoView(true)?;
    until("scroll to first row", || {
        (!boxes(&first).ok()?.is_empty()).then_some(())
    });
    assert!(boxes(&last)?.is_empty());
    let visible = text.GetVisibleRanges()?.GetElement(0)?;
    assert!(visible.GetText(-1)?.to_string().starts_with("🦊e\u{301}\n"));
    let lines = boxes(&full)?;
    let mut client = RECT::default();
    GetClientRect(message, &mut client)?;
    let dpi = GetDpiForWindow(message);
    let scale = |n: u32| (n * dpi + 48) / 96;
    let count = (client.bottom as u32 - 2 * scale(8)).div_ceil(scale(22));
    assert_eq!(lines.len(), count as usize, "{lines:?} {client:?}");
    let mut origin = POINT::default();
    ClientToScreen(message, &mut origin).ok()?;
    let bottom = origin.y + client.bottom - scale(8) as i32;
    for (i, &[x, y, w, h]) in lines.iter().enumerate() {
        let top = origin.y + scale(8) as i32 + i as i32 * scale(22) as i32;
        assert_eq!(y, top as f64);
        assert_eq!(h, (bottom - top).min(scale(22) as i32) as f64);
        assert!(x >= origin.x as f64 && x + w <= (origin.x + client.right) as f64);
    }
    let at = text.GetSelection()?.GetElement(0)?;
    assert_eq!(at.CompareEndpoints(start, &full, end)?, 0);
    first.MoveEndpointByRange(start, &last, end)?;
    assert!(first.GetText(-1)?.is_empty());
    last.ScrollIntoView(false)?;
    until("return to the last row", || {
        (!boxes(&last).ok()?.is_empty()).then_some(())
    });
    assert!(boxes(&accent)?.is_empty());
    full.Select()?;
    let words = format!("{}End", "river bank ".repeat(11));
    type_text(&words);
    until("soft wrap", || {
        (full.GetText(-1).ok()? == words.as_str() && boxes(&full).ok()?.len() > 1).then_some(())
    });
    let line = full.FindText(&"End".into(), false, false)?;
    line.ExpandToEnclosingUnit(TextUnit_Line)?;
    let tail = line.GetText(-1)?.to_string();
    assert!(tail.ends_with("End") && tail.len() < words.len());
    shortcut(root, message, &[VK_SHIFT, VK_HOME]);
    until("Shift Home selected the last visual line", || {
        (text
            .GetSelection()
            .ok()?
            .GetElement(0)
            .ok()?
            .Compare(&line)
            .ok()?
            .as_bool())
        .then_some(())
    });
    line.ExpandToEnclosingUnit(TextUnit_Paragraph)?;
    assert!(line.Compare(&full)?.as_bool());
    full.Select()?;
    let (tx, rx) = mpsc::channel();
    let listener: IUIAutomationEventHandler = Events(tx).into();
    for id in [selected, edited] {
        automation.AddAutomationEventHandler(id, &field, TreeScope_Element, None, &listener)?;
    }
    let burst = format!("{}🦊東京{}", "a".repeat(31), "é".repeat(38));
    for unit in burst.encode_utf16() {
        PostMessageW(Some(message), WM_CHAR, WPARAM(unit as usize), LPARAM(1))?;
    }
    let mut saw_edit = false;
    let mut saw_selection = false;
    let deadline = Instant::now() + Duration::from_secs(8);
    while !saw_edit || !saw_selection {
        let id = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("burst notification");
        saw_edit |= id == edited;
        saw_selection |= id == selected;
    }
    until("last character and caret", || {
        let caret = text.GetCaretRange(&mut active).ok()?;
        (full.GetText(-1).ok()? == burst.as_str()
            && active.as_bool()
            && caret.CompareEndpoints(start, &full, end).ok()? == 0
            && !boxes(&full).ok()?.is_empty())
        .then_some(())
    });
    for id in [selected, edited] {
        automation.RemoveAutomationEventHandler(id, &field, &listener)?;
    }
    shortcut(root, message, &[VK_CONTROL, VK_Z]);
    until("undo the posted characters together", || {
        (full.GetText(-1).ok()? == words.as_str()).then_some(())
    });
    Ok(full)
}
