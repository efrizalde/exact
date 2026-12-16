mod keys;
mod window;
pub(super) use keys::send;
pub(super) use window::{show, window};
use windows::Win32::{Foundation::*, Graphics::Gdi::*};

pub(super) fn pixels(hwnd: HWND, r: RECT) -> Vec<COLORREF> {
    unsafe {
        let dc = GetDC(Some(hwnd));
        assert!(!dc.is_invalid());
        let mut samples = Vec::new();
        for y in r.top..r.bottom {
            for x in r.left..r.left + 64 {
                samples.push(GetPixel(dc, x, y));
            }
        }
        ReleaseDC(Some(hwnd), dc);
        samples
    }
}
