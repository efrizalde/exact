//! Composite the Contract background and noneditable labels on the
//! presenter thread. WS_CLIPCHILDREN keeps local field ink independent.
use super::*;
use exact_windows_editor::tsf::Line;
use exact_windows_form::Label;
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    DirectWrite::*,
};

unsafe fn label(
    dc: HDC,
    label: &Label,
    viewport: Viewport,
    factory: &IDWriteFactory,
    target: &ID2D1DCRenderTarget,
) -> Result<()> {
    let area = viewport.physical(label.area);
    let bounds = RECT {
        right: viewport.pixels.0,
        bottom: viewport.pixels.1,
        ..Default::default()
    };
    let mut clip = RECT::default();
    if label.text.is_empty()
        || label.size <= 0.
        || !IntersectRect(&mut clip, &area, &bounds).as_bool()
    {
        return Ok(());
    }
    let format = label.style().format(factory)?;
    format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
    if !label.wrap {
        let trim = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            ..Default::default()
        };
        format.SetTrimming(&trim, &factory.CreateEllipsisTrimmingSign(&format)?)?;
    }
    let rgba = match viewport.contrast {
        Some(colors) if label.color as u8 != 0 => {
            let [r, g, b, _] = colors.text.0.to_le_bytes();
            [r, g, b, 255]
        }
        _ => label.color.to_be_bytes(),
    };
    let [r, g, b, a] = rgba.map(|n| n as f32 / 255.);
    let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a }, None)?;
    // Round the origin to the device grid, keeping the measured width in DIPs.
    let left = (area.left - clip.left) as f32 / viewport.scale();
    let top = (area.top - clip.top) as f32 / viewport.scale();
    let rect = D2D_RECT_F {
        left,
        top,
        right: left + label.area.w as f32,
        bottom: top + label.area.h as f32,
    };
    // No-wrap still honors explicit line breaks. Keep summaries on one line.
    let text: Vec<_> = label
        .text
        .encode_utf16()
        .map(|unit| match unit {
            10..=13 | 0x85 | 0x2028 | 0x2029 if !label.wrap => 32,
            other => other,
        })
        .collect();
    target.BindDC(dc, &clip)?;
    target.SetDpi(viewport.dpi as f32, viewport.dpi as f32);
    target.BeginDraw();
    target.DrawText(
        &text,
        &format,
        &rect,
        &brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        DWRITE_MEASURING_MODE_NATURAL,
    );
    target.EndDraw(None, None)
}

unsafe fn compose(
    page: &Page,
    view: Viewport,
    surface: &IDWriteBitmapRenderTarget,
    factory: &IDWriteFactory,
    target: &ID2D1DCRenderTarget,
) -> Result<HDC> {
    let (w, h) = view.pixels;
    let size = surface.GetSize()?;
    if (size.cx, size.cy) != (w, h) {
        surface.Resize(w as u32, h as u32)?;
    }
    let dc = surface.GetMemoryDC();
    if let Some(colors) = view.contrast {
        let bounds = RECT {
            right: w,
            bottom: h,
            ..Default::default()
        };
        SetDCBrushColor(dc, colors.paper);
        if FillRect(dc, &bounds, HBRUSH(GetStockObject(DC_BRUSH).0)) == 0 {
            return Err(E_FAIL.into());
        }
    } else {
        let frame = &page.painted.frame;
        let mut data = BITMAPINFO::default();
        data.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        data.bmiHeader.biWidth = frame.width as i32;
        data.bmiHeader.biHeight = -(frame.height as i32);
        data.bmiHeader.biPlanes = 1;
        data.bmiHeader.biBitCount = 32;
        SetStretchBltMode(dc, COLORONCOLOR);
        if StretchDIBits(
            dc,
            0,
            0,
            w,
            h,
            0,
            0,
            frame.width as i32,
            frame.height as i32,
            Some(frame.pixels.as_ptr().cast()),
            &data,
            DIB_RGB_COLORS,
            SRCCOPY,
        ) <= 0
        {
            return Err(E_FAIL.into());
        }
    }
    for item in &page.labels {
        label(dc, item, view, factory, target)?;
    }
    Ok(dc)
}

unsafe fn copy(hwnd: HWND, view: Viewport, dc: HDC) -> Result<bool> {
    let (w, h) = view.pixels;
    // The window or its contrast theme can change during the offscreen draw.
    if Viewport::read(hwnd)? != view {
        return Ok(false);
    }
    let window = GetDC(Some(hwnd));
    if window.is_invalid() {
        return Err(E_FAIL.into());
    }
    let result = BitBlt(window, 0, 0, w, h, Some(dc), 0, 0, SRCCOPY);
    ReleaseDC(Some(hwnd), window);
    result.map(|_| true)
}

pub(super) fn present(
    handle: usize,
    pages: impl IntoIterator<Item = (Page, Viewport)>,
    done: SyncSender<(Page, Option<Viewport>)>,
) -> Result<()> {
    unsafe {
        if SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_invalid() {
            return Err(E_FAIL.into());
        }
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let surface = factory
            .GetGdiInterop()?
            .CreateBitmapRenderTarget(None, 1, 1)?;
        let target = Line::software_target()?;
        for (page, view) in pages {
            let dc = compose(&page, view, &surface, &factory, &target)?;
            let copied = copy(HWND(handle as _), view, dc)?;
            if done.send((page, copied.then_some(view))).is_err() {
                break;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/desktop/labels.rs"]
mod labels;
