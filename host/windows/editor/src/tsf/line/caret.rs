use windows::Win32::{
    Foundation::*,
    UI::{Input::KeyboardAndMouse::GetFocus, WindowsAndMessaging::*},
};
use windows_core::Result;

pub(super) fn owned(hwnd: HWND) -> Result<Option<RECT>> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, None), &mut info)? };
    Ok((info.hwndCaret == hwnd).then_some(info.rcCaret))
}

pub(super) fn clear(hwnd: HWND) -> Result<()> {
    if owned(hwnd)?.is_some() {
        unsafe { DestroyCaret()? };
    }
    Ok(())
}

// The caret inverts the destination. Hide it while copying and publish
// its new position only after the field has committed the pixels.
pub(super) unsafe fn paint(
    hwnd: HWND,
    next: Option<RECT>,
    copy: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let Some(rect) = next.filter(|_| GetFocus() == hwnd) else {
        clear(hwnd)?;
        return copy();
    };
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let previous = owned(hwnd)?;
    let reuse = previous.is_some_and(|r| r.right - r.left == width && r.bottom - r.top == height);
    if reuse {
        HideCaret(Some(hwnd))?;
    } else if previous.is_some() {
        DestroyCaret()?;
    }
    let result = copy();
    if result.is_err() || GetFocus() != hwnd {
        clear(hwnd)?;
        return result;
    }
    if !reuse {
        CreateCaret(hwnd, None, width, height)?;
    }
    let moved = if previous == Some(rect) {
        Ok(())
    } else {
        SetCaretPos(rect.left, rect.top)
    };
    let shown = moved.and_then(|_| ShowCaret(Some(hwnd)));
    if shown.is_err() {
        clear(hwnd)?;
    }
    shown
}
