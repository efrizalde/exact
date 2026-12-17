#![cfg(windows)]
//! This executable has one test. Its window station has its own clipboard.
#[path = "../src/desktop/clipboard.rs"]
mod clipboard;
use windows::Win32::{
    Foundation::*,
    System::{
        DataExchange::*, Memory::*, Ole::CF_UNICODETEXT, StationsAndDesktops::*, Threading::*,
    },
    UI::WindowsAndMessaging::*,
};
use windows_core::{w, Owned, Result, HSTRING, PCWSTR};

struct Restore(HWINSTA, HDESK);
impl Drop for Restore {
    fn drop(&mut self) {
        unsafe {
            let _ = SetProcessWindowStation(self.0);
            let _ = SetThreadDesktop(self.1);
        }
    }
}

#[test]
#[ignore = "uses a new, noninteractive window station on Windows"]
fn seeded_unicode_clipboard_round_trip() -> Result<()> {
    unsafe {
        let name = HSTRING::from(format!("ExactClipboard{}", GetCurrentProcessId()));
        let station = Owned::new(CreateWindowStationW(
            &name,
            CWF_CREATE_ONLY,
            (WINSTA_CREATEDESKTOP
                | WINSTA_ACCESSCLIPBOARD
                | WINSTA_ACCESSGLOBALATOMS
                | WINSTA_READATTRIBUTES) as u32,
            None,
        )?);
        let desktop;
        let restore = Restore(
            GetProcessWindowStation()?,
            GetThreadDesktop(GetCurrentThreadId())?,
        );
        assert_ne!(*station, restore.0);
        SetProcessWindowStation(*station)?;
        desktop = Owned::new(CreateDesktopW(
            w!("ExactTest"),
            PCWSTR::null(),
            None,
            Default::default(),
            DESKTOP_CREATEWINDOW.0 | DESKTOP_READOBJECTS.0 | DESKTOP_WRITEOBJECTS.0,
            None,
        )?);
        SetThreadDesktop(*desktop)?;
        assert_eq!(GetProcessWindowStation()?, *station);
        assert_eq!(GetThreadDesktop(GetCurrentThreadId())?, *desktop);
        let window = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Exact clipboard"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        )?;
        let result = check(window);
        DestroyWindow(window)?;
        result
    }
}

unsafe fn check(hwnd: HWND) -> Result<()> {
    use exact_windows_editor::{
        tsf::{Motion, Store},
        Document, Field,
    };
    assert_eq!(CountClipboardFormats(), 0);
    assert_eq!(clipboard::paste(hwnd, true)?, None);
    clipboard::copy(hwnd, "A🦊\n一\r\n二\rC")?;
    OpenClipboard(Some(hwnd))?;
    let block = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0.into())?.0);
    let expected: Vec<u16> = "A🦊\r\n一\r\n二\r\nC\0".encode_utf16().collect();
    assert!(GlobalSize(block) >= expected.len() * 2);
    let raw = GlobalLock(block);
    assert!(!raw.is_null());
    assert_eq!(
        std::slice::from_raw_parts(raw.cast::<u16>(), expected.len()),
        expected
    );
    let _ = GlobalUnlock(block);
    CloseClipboard()?;
    let copied = GetClipboardSequenceNumber();
    assert!(clipboard::copy(hwnd, "cut\0off").is_err());
    assert_eq!(GetClipboardSequenceNumber(), copied);
    assert_eq!(clipboard::paste(hwnd, true)?.unwrap(), "A🦊\n一\n二\nC");
    assert_eq!(clipboard::paste(hwnd, false)?.unwrap(), "A🦊一二C");

    let field = Field {
        session: 1,
        generation: 1,
        node: 7,
    };
    let mut doc = Document::new(field, 1, "A🦊\n一B").unwrap();
    doc.select(1..5).unwrap();
    let store = Store::multiline(hwnd, doc);
    store.enable_history();
    let command = |msg| clipboard::replacement(hwnd, &store, msg, true);
    assert_eq!(command(WM_COPY)?, None);
    assert_eq!(store.selected_text()?, "🦊\n一");
    assert_eq!(clipboard::paste(hwnd, true)?.unwrap(), "🦊\n一");
    store.insert(&command(WM_CUT)?.unwrap())?;
    assert_eq!(store.selection(), 1..1);
    assert_eq!(store.take_edits()[0].replaced, 1..5);
    let sequence = GetClipboardSequenceNumber();
    assert_eq!(command(WM_CUT)?, None);
    assert_eq!(GetClipboardSequenceNumber(), sequence);
    assert!(store.undo()?);
    assert_eq!(store.selected_text()?, "🦊\n一");
    assert!(store.redo()?);
    store.navigate(Motion::End, false)?;
    store.insert(&command(WM_PASTE)?.unwrap())?;
    store.navigate(Motion::SelectAll, false)?;
    assert_eq!(store.selected_text()?, "AB🦊\n一");
    assert!(store.undo()?);
    store.navigate(Motion::SelectAll, false)?;
    assert_eq!(store.selected_text()?, "AB");

    // The first unit has no matching low surrogate.
    let bad = Owned::new(GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 4)?);
    let data = GlobalLock(*bad);
    assert!(!data.is_null());
    data.cast::<u16>().write(0xd800);
    let _ = GlobalUnlock(*bad);
    OpenClipboard(Some(hwnd))?;
    EmptyClipboard()?;
    SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(bad.0)))?;
    std::mem::forget(bad);
    CloseClipboard()?;
    assert!(command(WM_PASTE).is_err());
    assert_eq!(store.selected_text()?, "AB");
    Ok(())
}
