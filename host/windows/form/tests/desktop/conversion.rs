//! Observe composition through Windows automation from a separate process.
use super::*;
use std::sync::mpsc;
use windows::Win32::System::Ole::{SafeArrayGetElement, SafeArrayGetUBound, SafeArrayGetVartype};
use windows::Win32::System::Variant::VT_BSTR;
use windows_core::{implement, Ref, BSTR};

#[implement(IUIAutomationTextEditTextChangedEventHandler)]
struct Edits(mpsc::Sender<(TextEditChangeType, String)>);

impl IUIAutomationTextEditTextChangedEventHandler_Impl for Edits_Impl {
    fn HandleTextEditTextChangedEvent(
        &self,
        _: Ref<IUIAutomationElement>,
        kind: TextEditChangeType,
        strings: *const SAFEARRAY,
    ) -> Result<()> {
        let mut value = BSTR::default();
        unsafe {
            if strings.is_null()
                || SafeArrayGetVartype(strings)? != VT_BSTR
                || SafeArrayGetUBound(strings, 1)? != 0
            {
                return Err(E_UNEXPECTED.into());
            }
            SafeArrayGetElement(strings, &0, std::ptr::from_mut(&mut value).cast())?;
        }
        let _ = self.0.send((kind, value.to_string()));
        Ok(())
    }
}

#[test]
#[ignore = "requires a loaded Japanese IME and exclusive use of an unlocked Windows desktop"]
fn seeded_japanese_text_edit_ranges_follow_the_converting_clause() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let result = japanese();
        CoUninitialize();
        result
    }
}

unsafe fn japanese() -> Result<()> {
    let mut app = App(Command::new(env!("CARGO_BIN_EXE_exact-windows-form"))
        .spawn()
        .unwrap());
    let root = until("owned window", || find(app.0.id()));
    let child = |label| FindWindowExW(Some(root), None, w!("ExactField"), label).ok();
    let name = until("ordinary field", || child(w!("Display name")));
    let code = until("private field", || child(w!("Private demo code")));
    let _ = SetForegroundWindow(root);
    until("name focus", || (focus(root) == Some(name)).then_some(()));
    let ui: IUIAutomation3 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
    let field = ui.ElementFromHandle(name)?;
    assert!(ui
        .ElementFromHandle(code)?
        .GetCurrentPatternAs::<IUIAutomationTextEditPattern>(UIA_TextEditPatternId)
        .is_err());
    let plain: IUIAutomationTextPattern = field.GetCurrentPatternAs(UIA_TextPatternId)?;
    let full = plain.DocumentRange()?;
    let edit: IUIAutomationTextEditPattern = field
        .GetCurrentPatternAs(UIA_TextEditPatternId)
        .expect("ordinary field must expose TextEdit");
    assert!(edit.GetActiveComposition().is_err());
    assert!(edit.GetConversionTarget().is_err());
    press(root, name, VIRTUAL_KEY(0), 'Z' as u16);
    until("prefix", || (full.GetText(-1).ok()? == "Z").then_some(()));
    let thread = GetWindowThreadProcessId(name, None);
    let original = GetKeyboardLayout(thread);
    let mut loaded = vec![HKL::default(); GetKeyboardLayoutList(None) as usize];
    let read = GetKeyboardLayoutList(Some(&mut loaded));
    let jp = loaded[..read as usize]
        .iter()
        .find(|h| h.0 as usize & 0xffff == 0x0411)
        .expect("Japanese keyboard is not loaded");
    let switch = |layout: HKL| -> Result<()> {
        PostMessageW(
            Some(name),
            WM_INPUTLANGCHANGEREQUEST,
            WPARAM(0),
            LPARAM(layout.0 as isize),
        )?;
        until("keyboard layout", || {
            (GetKeyboardLayout(thread) == layout).then_some(())
        });
        Ok(())
    };
    switch(*jp)?;
    let key = |key| press(root, name, key, 0);
    key(VK_IME_ON);
    key(VK_DBE_HIRAGANA);
    for k in b"KYOUHAIITENKIDESU" {
        key(VIRTUAL_KEY(*k as u16));
    }
    until("phonetic input", || {
        (full.GetText(-1).ok()? == "Zきょうはいいてんきです").then_some(())
    });
    let (tx, rx) = mpsc::channel();
    let events = [
        TextEditChangeType_Composition,
        TextEditChangeType_CompositionFinalized,
    ];
    let [updates, commits] = events.map(
        |kind| -> Result<IUIAutomationTextEditTextChangedEventHandler> {
            let sink: IUIAutomationTextEditTextChangedEventHandler = Edits(tx.clone()).into();
            ui.AddTextEditTextChangedEventHandler(&field, TreeScope_Element, kind, None, &sink)?;
            Ok(sink)
        },
    );
    let handlers = [updates?, commits?];
    let (send, targets) = mpsc::channel();
    let focus: IUIAutomationEventHandler = ranges::Events(send).into();
    let event = UIA_TextEdit_ConversionTargetChangedEventId;
    ui.AddAutomationEventHandler(event, &field, TreeScope_Element, None, &focus)?;
    let target_changed = || {
        assert_eq!(
            targets
                .recv_timeout(Duration::from_secs(5))
                .expect("target event"),
            event
        )
    };
    let change = |kind| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let (what, s) = rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("composition event");
            println!("IME event {} units {}", what.0, s.encode_utf16().count());
            assert!(!s.contains('Z'));
            if kind == what {
                return s;
            }
        }
    };
    let reading = edit.GetActiveComposition()?;
    assert_eq!(reading.GetText(-1)?.to_string(), "きょうはいいてんきです");
    assert!(edit.GetConversionTarget().is_err());
    key(VK_SPACE);
    let changed = change(TextEditChangeType_Composition);
    target_changed();
    let first = until("first clause", || edit.GetConversionTarget().ok());
    let whole = edit.GetActiveComposition()?;
    assert!(first.GetText(-1)?.len() < whole.GetText(-1)?.len());
    let start = TextPatternRangeEndpoint_Start;
    let end = TextPatternRangeEndpoint_End;
    assert_eq!(first.CompareEndpoints(start, &whole, start)?, 0);
    let converted = whole.GetText(-1)?;
    assert!(!changed.is_empty() && converted.to_string().contains(&changed));
    assert!(changed.encode_utf16().count() < converted.len());
    key(VK_RIGHT);
    target_changed();
    until("next clause", || {
        let next = edit.GetConversionTarget().ok()?;
        (next.CompareEndpoints(start, &first, end).ok()? == 0).then_some(())
    });
    assert_eq!(edit.GetActiveComposition()?.GetText(-1)?, converted);
    key(VK_RETURN);
    assert_eq!(
        change(TextEditChangeType_CompositionFinalized),
        converted.to_string()
    );
    until("end of conversion", || {
        edit.GetActiveComposition().is_err().then_some(())
    });
    assert!(edit.GetConversionTarget().is_err());
    assert_eq!(full.GetText(-1)?.to_string(), format!("Z{converted}"));
    key(VK_K);
    key(VK_A);
    until("new input", || {
        (edit.GetActiveComposition().ok()?.GetText(-1).ok()? == "か").then_some(())
    });
    key(VK_ESCAPE);
    assert!(change(TextEditChangeType_CompositionFinalized).is_empty());
    assert_eq!(full.GetText(-1)?.to_string(), format!("Z{converted}"));
    assert!(edit.GetActiveComposition().is_err());
    let value: IUIAutomationValuePattern = field.GetCurrentPatternAs(UIA_ValuePatternId)?;
    let at_limit = "Z".repeat(48);
    value.SetValue(&at_limit.as_str().into())?;
    key(VK_K);
    key(VK_A);
    until("input over the limit", || {
        (edit.GetActiveComposition().ok()?.GetText(-1).ok()? == "か").then_some(())
    });
    key(VK_RETURN);
    assert!(change(TextEditChangeType_CompositionFinalized).is_empty());
    assert!(edit.GetActiveComposition().is_err());
    assert_eq!(full.GetText(-1)?.to_string(), at_limit);
    assert!(edit.GetConversionTarget().is_err());

    let before = "Z🦊カ🦉";
    let after = "Z🦊か🦉";
    let selection = || -> Result<String> {
        Ok(plain
            .GetSelection()?
            .GetElement(0)?
            .GetText(-1)?
            .to_string())
    };
    let reconvert = |syllable: &str, keys: &[VIRTUAL_KEY]| -> Result<()> {
        plain
            .DocumentRange()?
            .FindText(&syllable.into(), false, false)?
            .Select()?;
        assert_eq!(selection()?, syllable);
        shortcut(root, name, keys);
        choose(root, name, VK_N);
        until("menu reconversion", || edit.GetActiveComposition().ok());
        Ok(())
    };
    let marked = |syllable: &str| {
        until(syllable, || {
            (edit.GetActiveComposition().ok()?.GetText(-1).ok()? == syllable).then_some(())
        });
    };
    let check_and_undo = || -> Result<()> {
        assert_eq!(change(TextEditChangeType_CompositionFinalized), "か");
        assert!(edit.GetActiveComposition().is_err());
        assert_eq!(value.CurrentValue()?.to_string(), after);
        shortcut(root, name, &[VK_CONTROL, VK_Z]);
        until("undo reconversion and restore selection", || {
            (value.CurrentValue().ok()? == before && selection().ok()? == "カ").then_some(())
        });
        Ok(())
    };
    value.SetValue(&before.into())?;
    reconvert("カ", &[VK_APPS])?;
    key(VK_F6);
    marked("か");
    key(VK_RETURN);
    check_and_undo()?;
    shortcut(root, name, &[VK_CONTROL, VK_Y]);
    until("redo reconversion", || {
        (value.CurrentValue().ok()? == after).then_some(())
    });

    // Returning to the original reading must leave the previous Undo step intact.
    reconvert("か", &[VK_SHIFT, VK_F10])?;
    key(VK_F7);
    marked("カ");
    key(VK_ESCAPE);
    marked("か");
    key(VK_ESCAPE);
    check_and_undo()?;
    ui.RemoveAutomationEventHandler(event, &field, &focus)?;
    for handler in handlers {
        ui.RemoveTextEditTextChangedEventHandler(&field, &handler)?;
    }
    switch(original)?;
    PostMessageW(Some(root), WM_CLOSE, WPARAM(0), LPARAM(0))?;
    assert!(until("form exit", || app.0.try_wait().unwrap()).success());
    Ok(())
}
