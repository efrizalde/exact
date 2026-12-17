//! Run the actual GUI binary on a private desktop without sending system input.
use super::*;
use std::{fs, io::Write, path::PathBuf};
use windows::Win32::System::Threading::*;
use windows_core::{Owned, HSTRING, PCWSTR, PWSTR};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

struct Process(Owned<HANDLE>);

impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            if WaitForSingleObject(*self.0, 0) == WAIT_TIMEOUT {
                let _ = TerminateProcess(*self.0, 1);
            }
        }
    }
}

#[test]
#[ignore = "requires a signed-in Windows session for the editor and UI Automation"]
fn seeded_launch_checks_fields_and_routes_in_one_binary() -> Result<()> {
    let desktop = isolated::enter()?;
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let result = exercise(desktop.as_ref());
        CoUninitialize();
        result
    }
}

unsafe fn exercise(desktop: &HSTRING) -> Result<()> {
    let exe = env!("CARGO_BIN_EXE_exact-windows-form");
    let path = std::env::temp_dir().join(format!("Exact 東京 {}.plan", std::process::id()));
    let mut file = fs::File::create_new(&path).unwrap();
    let fixture = Fixture(path);
    let encode = |src: &str| contract::compile(src).unwrap().encode();
    file.write_all(&encode(include_str!(
        "../../../tests/reading-list.contract"
    )))
    .unwrap();
    drop(file);
    let start = |url: &str| -> Result<(Process, u32)> {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
        let mut command = wide(&format!("\"{exe}\" \"{}\" {url}", fixture.0.display()));
        let mut name: Vec<_> = desktop.iter().copied().chain([0]).collect();
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(name.as_mut_ptr()),
            ..Default::default()
        };
        let mut info = PROCESS_INFORMATION::default();
        CreateProcessW(
            &HSTRING::from(exe),
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            false,
            Default::default(),
            None,
            PCWSTR::null(),
            &startup,
            &mut info,
        )?;
        let process = Process(Owned::new(info.hProcess));
        CloseHandle(info.hThread)?;
        Ok((process, info.dwProcessId))
    };
    let close = |stage: &str, app: Process, hwnd, success| -> Result<()> {
        PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))?;
        assert_eq!(
            WaitForSingleObject(*app.0, 8000),
            WAIT_OBJECT_0,
            "closing {stage}, window still exists = {}",
            IsWindow(Some(hwnd)).as_bool()
        );
        let mut status = 0;
        GetExitCodeProcess(*app.0, &mut status)?;
        assert_eq!(status == 0, success);
        Ok(())
    };
    let (reading, pid) = start("/read/navigation")?;
    let root = until("reading list", || find(pid));
    assert!(FindWindowExW(Some(root), None, w!("ExactField"), None).is_err());
    close("Reading list", reading, root, true)?;

    fs::write(&fixture.0, encode(include_str!("../../letter.contract"))).unwrap();
    let (draft, pid) = start("/")?;
    let root = until("draft", || find(pid));
    let subject = until("Subject", || {
        let child = FindWindowExW(Some(root), None, w!("ExactField"), w!("Subject")).ok()?;
        IsWindowVisible(child).as_bool().then_some(child)
    });
    let client: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
    let title = client.ElementFromHandle(subject)?;
    assert_eq!(title.CurrentProcessId()? as u32, pid);
    let value: IUIAutomationValuePattern = title.GetCurrentPatternAs(UIA_ValuePatternId)?;
    assert_eq!(value.CurrentValue()?.to_string(), "Weekend plans");
    assert!(!value.CurrentIsReadOnly()?.as_bool());
    value.SetValue(&"東京 🦊".into())?;
    assert_eq!(value.CurrentValue()?.to_string(), "東京 🦊");
    close("Letter", draft, root, true)?;
    assert!(value.CurrentValue().is_err());

    fs::write(&fixture.0, encode(include_str!("../../journal.contract"))).unwrap();
    let (journal, pid) = start("/stop/Bay")?;
    let root = until("journal", || find(pid));
    check_journal(&client, root)?;
    close("Journal", journal, root, true)?;

    fs::write(&fixture.0, encode(include_str!("../../packing.contract"))).unwrap();
    let (packing, pid) = start("/")?;
    let root = until("packing list", || find(pid));
    check_packing(&client, root)?;
    close("Packing", packing, root, true)?;

    let review = r#"routes nav:
  edit "/":
    review "/review"

component Review:
  state draft = ""
  action change(value: string):
    draft = value
  action preview:
    nav = push(nav, path("review"))
  view:
    column padding=20:
      if top(nav).name == "edit":
        input aria-label="Draft" value=draft input=change submit=preview height=42
      else:
        text draft height=32
"#;
    fs::write(&fixture.0, encode(review)).unwrap();
    let (preview, pid) = start("/")?;
    let root = until("preview", || find(pid));
    let draft = || {
        until("Draft", || {
            let child = FindWindowExW(Some(root), None, w!("ExactField"), w!("Draft")).ok()?;
            IsWindowVisible(child).as_bool().then_some(child)
        })
    };
    let original = draft();
    let field: IUIAutomationValuePattern = client
        .ElementFromHandle(original)?
        .GetCurrentPatternAs(UIA_ValuePatternId)?;
    field.SetValue(&"First".into())?;
    key(root, original, WM_KEYDOWN, VK_RETURN, 1)?;
    until("removed last field", || {
        (!IsWindow(Some(original)).as_bool()).then_some(())
    });
    key(root, root, WM_KEYDOWN, VK_BROWSER_BACK, 1)?;
    let current = draft();
    focused(root, current);
    assert!(field.CurrentValue().is_err());
    let field: IUIAutomationValuePattern = client
        .ElementFromHandle(current)?
        .GetCurrentPatternAs(UIA_ValuePatternId)?;
    assert_eq!(field.CurrentValue()?.to_string(), "First");
    close("restored draft", preview, root, true)?;

    fs::write(&fixture.0, encode(include_str!("../../pickup.contract"))).unwrap();
    let (copy, pid) = start("/")?;
    let root = until("pickup", || find(pid));
    for (label, kind) in [
        (w!("Pickup code"), UIA_EditControlTypeId),
        (w!("Directions"), UIA_DocumentControlTypeId),
    ] {
        let hwnd = until("read-only field", || {
            let child = FindWindowExW(Some(root), None, w!("ExactField"), label).ok()?;
            IsWindowVisible(child).as_bool().then_some(child)
        });
        let field = client.ElementFromHandle(hwnd)?;
        assert!(field.CurrentIsKeyboardFocusable()?.as_bool());
        assert_eq!(field.CurrentControlType()?, kind);
        if kind == UIA_EditControlTypeId {
            let value: IUIAutomationValuePattern = field.GetCurrentPatternAs(UIA_ValuePatternId)?;
            assert!(value.CurrentIsReadOnly()?.as_bool());
            assert!(value.SetValue(&"wrong".into()).is_err());
            assert_eq!(value.CurrentValue()?.to_string(), "FERN-204");
        }
        let text: IUIAutomationTextPattern = field.GetCurrentPatternAs(UIA_TextPatternId)?;
        let range = text.DocumentRange()?;
        let expected = range.GetText(-1)?;
        assert!(!expected.is_empty());
        let id = UIA_IsReadOnlyAttributeId;
        assert!(bool::try_from(&range.GetAttributeValue(id)?)?);
        assert!(range.FindAttribute(id, &false.into(), false).is_err());
        let full = range.FindAttribute(id, &true.into(), true)?;
        full.Select()?;
        assert_eq!(text.GetSelection()?.GetElement(0)?.GetText(-1)?, expected);
    }
    close("Pickup", copy, root, true)?;

    let (bad, pid) = start("/read/navigation")?;
    let dialog = until("refused form URL", || {
        assert!(find(pid).is_none());
        owned(pid, w!("#32770"))
    });
    close("invalid URL dialog", bad, dialog, false)
}

unsafe fn focused(root: HWND, target: HWND) {
    until("focus before keyboard input", || {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(GetWindowThreadProcessId(root, None), &mut info).ok()?;
        (info.hwndFocus == target).then_some(())
    })
}

unsafe fn key(
    root: HWND,
    target: HWND,
    message: u32,
    key: VIRTUAL_KEY,
    flags: isize,
) -> Result<()> {
    focused(root, target);
    PostMessageW(Some(target), message, WPARAM(key.0 as usize), LPARAM(flags))
}

unsafe fn check_journal(client: &IUIAutomation, root: HWND) -> Result<()> {
    let place = until("Next stop", || {
        let child = FindWindowExW(Some(root), None, w!("ExactField"), w!("Next stop")).ok()?;
        IsWindowVisible(child).as_bool().then_some(child)
    });
    let field = client.ElementFromHandle(place)?;
    let value: IUIAutomationValuePattern = field.GetCurrentPatternAs(UIA_ValuePatternId)?;
    let text: IUIAutomationTextPattern = field.GetCurrentPatternAs(UIA_TextPatternId)?;
    let sample = sampler(root)?;
    // The middle of the heading sits 71 logical pixels below the client top.
    let heading = || sample(root, 22, 61);
    let original = until("initial heading", || {
        let ink = heading();
        ink.iter().any(|p| *p != ink[0]).then_some(ink)
    });
    value.SetValue(&"東京/東".into())?;
    key(root, place, WM_KEYDOWN, VK_RETURN, 1)?;
    until("submitted stop", || (heading() != original).then_some(()));
    text.DocumentRange()?.Select()?;
    key(root, place, WM_SYSKEYDOWN, VK_LEFT, (1 << 29) | 1)?;
    until("previous stop", || (heading() == original).then_some(()));
    assert_eq!(
        text.GetSelection()?.GetElement(0)?.GetText(-1)?.to_string(),
        "東京/東"
    );
    assert_eq!(value.CurrentValue()?.to_string(), "東京/東");
    let visit = FindWindowExW(Some(root), None, w!("Button"), w!("Visit"))?;
    SendMessageW(visit, BM_CLICK, None, None);
    until("visited stop", || (heading() != original).then_some(()));
    key(root, visit, WM_KEYDOWN, VK_BROWSER_BACK, 1)?;
    until("browser Back", || (heading() == original).then_some(()));
    let notes = FindWindowExW(Some(root), None, w!("ExactField"), w!("Trip notes"))?;
    key(root, visit, WM_KEYDOWN, VK_TAB, 1)?;
    key(root, notes, WM_KEYDOWN, VK_TAB, 1)?;
    focused(root, place);
    assert_eq!(SendMessageW(place, WM_UNDO, None, None).0, 1);
    assert_eq!(value.CurrentValue()?.to_string(), "");
    Ok(())
}

unsafe fn check_packing(client: &IUIAutomation, root: HWND) -> Result<()> {
    let child = |class, label| {
        let hwnd = FindWindowExW(Some(root), None, class, label).ok()?;
        IsWindowVisible(hwnd).as_bool().then_some(hwnd)
    };
    let field = |label| until("packing field", || child(w!("ExactField"), label));
    let show = || until("Show reminder", || child(w!("Button"), w!("Show reminder")));
    let press = |hwnd, k| key(root, hwnd, WM_KEYDOWN, k, 1);
    let destination = field(w!("Destination"));
    let notes = field(w!("Things to pack"));
    let place = client.ElementFromHandle(destination)?;
    let value: IUIAutomationValuePattern = place.GetCurrentPatternAs(UIA_ValuePatternId)?;
    let text: IUIAutomationTextPattern = place.GetCurrentPatternAs(UIA_TextPatternId)?;
    let mut button = show();
    assert!(child(w!("ExactField"), w!("Reminder")).is_none());
    value.SetValue(&"東京 🦊".into())?;
    let range = text.DocumentRange()?;
    let end = TextPatternRangeEndpoint_End;
    assert_eq!(range.Move(TextUnit_Character, i32::MAX)?, 3);
    assert_eq!(range.GetText(-1)?.to_string(), "🦊");
    assert_eq!(range.Move(TextUnit_Character, 1)?, 0);
    assert_eq!(range.GetText(-1)?.to_string(), "🦊");
    assert_eq!(
        range.MoveEndpointByUnit(end, TextUnit_Character, i32::MIN)?,
        -4
    );
    assert!(range.GetText(-1)?.is_empty());
    assert_eq!(range.Move(TextUnit_Character, i32::MAX)?, 4);
    assert_eq!(
        range.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -2)?,
        -2
    );
    assert_eq!(range.GetText(-1)?.to_string(), " 🦊");
    text.DocumentRange()?.Select()?;
    press(destination, VK_RETURN)?;
    let reminder = field(w!("Reminder"));
    assert!(!IsWindow(Some(button)).as_bool());
    assert_eq!(field(w!("Things to pack")), notes);
    assert_eq!(
        text.GetSelection()?.GetElement(0)?.GetText(-1)?.to_string(),
        "東京 🦊"
    );
    press(destination, VK_TAB)?;
    focused(root, reminder);
    let old = client.ElementFromHandle(reminder)?;
    let initial: IUIAutomationValuePattern = old.GetCurrentPatternAs(UIA_ValuePatternId)?;
    let held: IUIAutomationTextPattern = old.GetCurrentPatternAs(UIA_TextPatternId)?;
    let range = held.DocumentRange()?;
    assert_eq!(initial.CurrentValue()?.to_string(), "Bring water");
    initial.SetValue(&"Bring tea".into())?;
    press(reminder, VK_RETURN)?;
    button = show();
    focused(root, button);
    assert!(!IsWindow(Some(reminder)).as_bool());
    assert!(initial.CurrentValue().is_err());
    assert!(range.GetText(-1).is_err());

    // Each replacement occupies the tab position of the retired control.
    for _ in 0..3 {
        press(button, VK_RETURN)?;
        let next = field(w!("Reminder"));
        focused(root, next);
        assert!(initial.SetValue(&"expired".into()).is_err());
        let current: IUIAutomationValuePattern = client
            .ElementFromHandle(next)?
            .GetCurrentPatternAs(UIA_ValuePatternId)?;
        assert_eq!(current.CurrentValue()?.to_string(), "Bring tea");
        assert_eq!(SendMessageW(next, WM_UNDO, None, None).0, 0);
        press(next, VK_BROWSER_BACK)?;
        button = show();
        focused(root, button);
        assert!(current.CurrentValue().is_err());
    }
    press(button, VK_TAB)?;
    press(notes, VK_TAB)?;
    focused(root, destination);
    assert_eq!(value.CurrentValue()?.to_string(), "東京 🦊");
    assert_eq!(SendMessageW(destination, WM_UNDO, None, None).0, 1);
    assert_eq!(value.CurrentValue()?.to_string(), "");
    Ok(())
}
