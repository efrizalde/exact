use windows::Win32::{
    Foundation::*,
    System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
};
use windows_core::{Error, Owned, Result};

const TEXT: u32 = CF_UNICODETEXT.0 as u32;
const MAX_UNITS: usize = 8 * 1024 * 1024;

struct Clipboard;
impl Clipboard {
    fn open(hwnd: HWND) -> Result<Self> {
        unsafe { OpenClipboard(Some(hwnd))? };
        Ok(Self)
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

unsafe fn locked<T>(block: HGLOBAL, use_data: impl FnOnce(*mut u16) -> Result<T>) -> Result<T> {
    let data = GlobalLock(block);
    if data.is_null() {
        return Err(Error::from_thread());
    }
    let result = use_data(data.cast());
    // Releasing the last lock returns zero with ERROR_SUCCESS.
    SetLastError(ERROR_SUCCESS);
    if GlobalUnlock(block).is_err() && GetLastError() != ERROR_SUCCESS {
        return Err(Error::from_thread());
    }
    result
}

fn lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub(super) fn copy(hwnd: HWND, text: &str) -> Result<()> {
    if text.contains('\0') || text.len() > MAX_UNITS * 3 {
        return Err(E_INVALIDARG.into());
    }
    let native = lf(text).replace('\n', "\r\n");
    let size = native.encode_utf16().count() + 1;
    if size > MAX_UNITS {
        return Err(E_INVALIDARG.into());
    }
    unsafe {
        let block = Owned::new(GlobalAlloc(GMEM_MOVEABLE, size * 2)?);
        locked(*block, |data| {
            for (i, unit) in native.encode_utf16().chain([0]).enumerate() {
                data.add(i).write(unit);
            }
            Ok(())
        })?;
        // Finish allocation and conversion before disturbing the clipboard.
        let _clipboard = Clipboard::open(hwnd)?;
        EmptyClipboard()?;
        SetClipboardData(TEXT, Some(HANDLE(block.0)))?;
        std::mem::forget(block);
        Ok(())
    }
}

pub(super) fn has_text() -> bool {
    unsafe { IsClipboardFormatAvailable(TEXT).is_ok() }
}

pub(super) fn paste(hwnd: HWND, multiline: bool) -> Result<Option<String>> {
    let text = unsafe {
        let _clipboard = Clipboard::open(hwnd)?;
        if !has_text() {
            return Ok(None);
        }
        let block = HGLOBAL(GetClipboardData(TEXT)?.0);
        let size = GlobalSize(block) / 2;
        if size == 0 || size > MAX_UNITS {
            return Err(E_INVALIDARG.into());
        }
        locked(block, |data| {
            let data = std::slice::from_raw_parts(data, size);
            let end = data.iter().position(|&u| u == 0).ok_or(E_INVALIDARG)?;
            String::from_utf16(&data[..end]).map_err(|_| E_INVALIDARG.into())
        })?
    };
    let text = if multiline {
        lf(&text)
    } else {
        text.replace(['\r', '\n'], "")
    };
    Ok((!text.is_empty()).then_some(text))
}

pub(super) fn replacement(
    hwnd: HWND,
    store: &exact_windows_editor::tsf::Store,
    command: u32,
    multiline: bool,
) -> Result<Option<String>> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    store.stop_group();
    if command == WM_PASTE {
        return paste(hwnd, multiline);
    }
    if store.selection().is_empty() {
        return Ok(None);
    }
    if command == WM_CLEAR {
        return Ok(Some(String::new()));
    }
    copy(hwnd, &store.selected_text()?)?;
    Ok((command == WM_CUT).then(String::new))
}
