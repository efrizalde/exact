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
    let close = |app: Process, hwnd, success| -> Result<()> {
        PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))?;
        assert_eq!(WaitForSingleObject(*app.0, 8000), WAIT_OBJECT_0);
        let mut status = 0;
        GetExitCodeProcess(*app.0, &mut status)?;
        assert_eq!(status == 0, success);
        Ok(())
    };
    let (reading, pid) = start("/read/navigation")?;
    let root = until("reading list", || find(pid));
    assert!(FindWindowExW(Some(root), None, w!("ExactField"), None).is_err());
    close(reading, root, true)?;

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
    close(draft, root, true)?;
    assert!(value.CurrentValue().is_err());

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
    close(copy, root, true)?;

    let (bad, pid) = start("/read/navigation")?;
    let dialog = until("refused form URL", || {
        assert!(find(pid).is_none());
        owned(pid, w!("#32770"))
    });
    close(bad, dialog, false)
}
