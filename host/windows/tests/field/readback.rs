use super::*;

pub(super) fn pixels_across(hwnd: HWND, area: RECT, width: i32) -> Result<Vec<u32>> {
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let h = area.bottom - area.top;
        let copy =
            factory
                .GetGdiInterop()?
                .CreateBitmapRenderTarget(None, width as u32, h as u32)?;
        let dc = copy.GetMemoryDC();
        let src = GetDC(Some(hwnd));
        assert!(!src.is_invalid());
        let result = BitBlt(dc, 0, 0, width, h, Some(src), area.left, area.top, SRCCOPY);
        ReleaseDC(Some(hwnd), src);
        result?;
        // DirectWrite's memory DC holds a top-down, 32-bit DIB. Finish
        // the copy before reading it and return the RGB values in COLORREF order.
        GdiFlush().ok()?;
        let mut dib = DIBSECTION::default();
        let size = size_of::<DIBSECTION>() as i32;
        let bitmap = GetCurrentObject(dc, OBJ_BITMAP);
        assert_eq!(
            GetObjectW(bitmap, size, Some(std::ptr::from_mut(&mut dib).cast())),
            size
        );
        let bits = dib.dsBm;
        assert_eq!(
            (bits.bmWidthBytes, bits.bmHeight, bits.bmBitsPixel),
            (width * 4, h, 32)
        );
        assert!(!bits.bmBits.is_null());
        let data = std::slice::from_raw_parts(bits.bmBits.cast::<u32>(), (width * h) as usize);
        Ok(data.iter().map(|p| p.swap_bytes() >> 8).collect())
    }
}
