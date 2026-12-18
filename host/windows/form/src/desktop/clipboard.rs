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

fn lf(units: impl Iterator<Item = u16>) -> impl Iterator<Item = u16> {
    let mut cr = false;
    units.filter_map(move |u| {
        let skip = cr && u == 10;
        cr = u == 13;
        (!skip).then_some(if cr { 10 } else { u })
    })
}

fn copy(hwnd: HWND, store: &exact_windows_editor::tsf::Store) -> Result<()> {
    let text = store.selected_rope()?;
    let mut size = text.len_utf16_cu() + 1;
    for chunk in text.chunks() {
        if chunk.contains('\0') {
            return Err(E_INVALIDARG.into());
        }
        // Rope chunks never split a CRLF. Only lone breaks need another unit.
        size += chunk.bytes().filter(|&c| c == b'\n').count();
        if chunk.contains('\r') {
            size += chunk.matches('\r').count();
            size -= 2 * chunk.matches("\r\n").count();
        }
        if size > MAX_UNITS {
            return Err(E_INVALIDARG.into());
        }
    }
    unsafe {
        let block = Owned::new(GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size * 2)?);
        locked(*block, |data| {
            let output = std::slice::from_raw_parts_mut(data, size);
            // Leave the final zero from GlobalAlloc as the terminator.
            let mut dest = output[..size - 1].iter_mut();
            for chunk in text.chunks() {
                for u in lf(chunk.encode_utf16()) {
                    if u == 10 {
                        *dest.next().ok_or(E_INVALIDARG)? = 13;
                    }
                    *dest.next().ok_or(E_INVALIDARG)? = u;
                }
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
        // GlobalSize includes any padding beyond the text terminator.
        let size = (GlobalSize(block) / 2).min(MAX_UNITS);
        if size == 0 {
            return Err(E_INVALIDARG.into());
        }
        locked(block, |data| {
            let data = std::slice::from_raw_parts(data, size);
            let end = data.iter().position(|&u| u == 0).ok_or(E_INVALIDARG)?;
            // Each non-ASCII UTF-16 unit can need up to two extra UTF-8 bytes.
            let wide = data[..end].iter().filter(|&&u| u >= 128).count();
            let mut text = String::with_capacity(end + 2 * wide);
            let mut cr = false;
            for ch in char::decode_utf16(data[..end].iter().copied()) {
                let ch = ch.map_err(|_| E_INVALIDARG)?;
                if ch != '\r' && ch != '\n' {
                    text.push(ch);
                } else if multiline && !(cr && ch == '\n') {
                    text.push('\n');
                }
                cr = ch == '\r';
            }
            Ok(text)
        })?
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
    copy(hwnd, store)?;
    Ok((command == WM_CUT).then(String::new))
}
