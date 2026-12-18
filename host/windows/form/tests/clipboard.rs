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
    let field = Field {
        session: 1,
        generation: 1,
        node: 7,
    };
    let copy = |text: &str| {
        let mut doc = Document::new(field, 1, text).unwrap();
        doc.select(0..doc.units()).unwrap();
        clipboard::replacement(hwnd, &Store::multiline(hwnd, doc), WM_COPY, true)
    };
    assert_eq!(CountClipboardFormats(), 0);
    assert_eq!(clipboard::paste(hwnd, true)?, None);
    copy("A🦊\n一\r\n二\rC")?;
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
    assert!(copy("cut\0off").is_err());
    assert_eq!(GetClipboardSequenceNumber(), copied);
    assert_eq!(clipboard::paste(hwnd, true)?.unwrap(), "A🦊\n一\n二\nC");
    assert_eq!(clipboard::paste(hwnd, false)?.unwrap(), "A🦊一二C");

    for size in [LIMIT / 16, LIMIT] {
        large_selection(hwnd, field, size)?;
    }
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

    // Stripping a line break must not join two unpaired surrogates.
    external(hwnd, 3, |data| data.copy_from_slice(&[0xd800, 10, 0xdc00]))?;
    assert!(command(WM_PASTE).is_err());
    assert!(clipboard::paste(hwnd, false).is_err());
    assert_eq!(store.selected_text()?, "AB");

    // The same allocation can hold a short string or an oversized one.
    external(hwnd, LIMIT, |data| data.fill(65))?;
    assert!(command(WM_PASTE).is_err());
    external(hwnd, LIMIT, |data| data[0] = 65)?;
    assert_eq!(command(WM_PASTE)?.as_deref(), Some("A"));
    Ok(())
}

const LIMIT: usize = 8 * 1024 * 1024;

unsafe fn external(hwnd: HWND, units: usize, fill: impl FnOnce(&mut [u16])) -> Result<()> {
    let block = Owned::new(GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, (units + 1) * 2)?);
    let data = GlobalLock(*block);
    assert!(!data.is_null());
    fill(std::slice::from_raw_parts_mut(data.cast::<u16>(), units));
    let _ = GlobalUnlock(*block);
    OpenClipboard(Some(hwnd))?;
    EmptyClipboard()?;
    SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(block.0)))?;
    std::mem::forget(block);
    CloseClipboard()
}

// Count requests to Rust's allocator on this test thread. Windows owns
// the clipboard block, which is allocated separately with GlobalAlloc.
use std::alloc::{GlobalAlloc as Allocator, Layout, System};
thread_local! {
    static REQUESTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct Counting;
#[global_allocator]
static HEAP: Counting = Counting;

unsafe impl Allocator for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = REQUESTED.try_with(|n| n.set(n.get().saturating_add(layout.size())));
        System.alloc(layout)
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = REQUESTED.try_with(|n| n.set(n.get().saturating_add(size)));
        System.realloc(ptr, layout, size)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

fn large_selection(hwnd: HWND, field: exact_windows_editor::Field, size: usize) -> Result<()> {
    use exact_windows_editor::{tsf::Store, Document};
    // Two CRLFs, the surrogate pair and the terminator fill seven units.
    let letter = if size == LIMIT { "a" } else { "猫" };
    let draft = format!("L{}\n\n🦊XR", letter.repeat(size - 7));
    let mut doc = Document::new(field, 1, &draft).unwrap();
    let end = size - 2;
    doc.select(1..end).unwrap();
    let store = Store::multiline(hwnd, doc);
    let transfer = |msg| clipboard::replacement(hwnd, &store, msg, true);
    REQUESTED.set(0);
    assert_eq!(transfer(WM_COPY)?, None);
    let copy = REQUESTED.get();
    REQUESTED.set(0);
    let pasted = transfer(WM_PASTE)?.unwrap();
    let paste = REQUESTED.get();
    assert_eq!(pasted.len(), draft.len() - 3);
    assert!(pasted == draft[1..draft.len() - 2]);

    // Allow room for the UTF-8 result and a fixed amount of scratch space.
    assert!(copy < 64 * 1024);
    assert!(paste < pasted.len() + 64 * 1024, "paste requested {paste}");
    if size < LIMIT {
        return Ok(());
    }

    // The extra X fits in the selection but not in the exported text.
    store.select_span(1..end + 1)?;
    let sequence = unsafe { GetClipboardSequenceNumber() };
    REQUESTED.set(0);
    let refused = transfer(WM_CUT);
    let cut = REQUESTED.get();
    assert!(refused.is_err());
    assert_eq!(unsafe { GetClipboardSequenceNumber() }, sequence);
    assert_eq!(store.selection(), 1..end + 1);
    assert!(store.take_edits().is_empty());
    println!("Rust bytes requested for copy {copy}, paste {paste}, refused cut {cut}");
    assert!(cut < 64 * 1024);
    Ok(())
}
