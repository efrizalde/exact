use exact_windows_editor::tsf::{Line, Store};
use std::time::{Duration, Instant};
use windows::{
    core::Result,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{TextServices::TS_E_NOLAYOUT, WindowsAndMessaging::*},
    },
};

pub(super) fn await_paint(hwnd: HWND, deadline: Instant) -> Result<()> {
    unsafe {
        while !GetUpdateRect(hwnd, None, false).as_bool() {
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_millis();
            assert!(remaining > 0, "missing repaint after shaping");
            MsgWaitForMultipleObjectsEx(None, remaining as u32, QS_PAINT, MWMO_INPUTAVAILABLE);
        }
        ValidateRect(Some(hwnd), None).ok()?;
    }
    Ok(())
}

pub(super) fn draw_at(
    hwnd: HWND,
    line: &Line,
    store: &Store,
    area: RECT,
    dpi: u32,
) -> Result<usize> {
    let shaped = match line.draw(store, area, dpi, 0) {
        Err(e) if e.code() == TS_E_NOLAYOUT => finish(hwnd, line, store, area, dpi)?,
        result => result?,
    };
    unsafe {
        GdiFlush().ok()?;
    }
    Ok(shaped)
}

pub(super) fn finish(
    hwnd: HWND,
    line: &Line,
    store: &Store,
    area: RECT,
    dpi: u32,
) -> Result<usize> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "layout did not converge");
        await_paint(hwnd, deadline)?;
        match line.draw(store, area, dpi, 0) {
            Err(e) if e.code() == TS_E_NOLAYOUT => (),
            result => return result,
        }
    }
}
