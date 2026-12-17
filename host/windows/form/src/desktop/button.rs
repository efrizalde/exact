//! Keep one native button for the lifetime of each fixed press target.
use super::*;
use exact_windows_form::ButtonId;
use windows_core::PCWSTR;

pub(super) struct PushButton {
    pub hwnd: HWND,
    pub id: ButtonId,
    displayed: Cell<u64>,
    pub(super) area: Cell<RECT>,
    font: Cell<HFONT>,
    typography: Cell<Option<(u32, f32)>>,
}

impl PushButton {
    pub unsafe fn new(parent: HWND, button: &Button) -> Result<Self> {
        // Escape ampersands so Windows displays the authored text literally.
        let caption: Vec<_> = button
            .caption
            .replace('&', "&&")
            .encode_utf16()
            .chain([0])
            .collect();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("BUTTON"),
            PCWSTR(caption.as_ptr()),
            WS_CHILD | WS_TABSTOP | WINDOW_STYLE(BS_NOTIFY as u32),
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?;
        Ok(Self {
            hwnd,
            id: button.id,
            displayed: Cell::default(),
            area: Cell::default(),
            font: Cell::default(),
            typography: Cell::default(),
        })
    }

    pub fn invalidate_font(&self) {
        self.typography.set(None);
    }

    unsafe fn fit_font(&self, view: Viewport, caption: &str, area: RECT) -> Result<HFONT> {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            metrics.cbSize,
            Some((&raw mut metrics).cast()),
            0,
            view.dpi,
        )?;
        let mut face = metrics.lfMessageFont;
        // The system font may already be enlarged. Apply the preference once
        // to a 9 pt caption, keeping the user's system font as the floor.
        let original = face.lfHeight;
        let base = original.abs();
        let mut height = if view.text_scale > 1. {
            (12. * view.scale() * view.text_scale).round() as i32
        } else {
            base
        };
        let pad = (8. * view.scale()).ceil() as i32;
        let width = area.right - area.left - pad;
        let room = area.bottom - area.top - pad;
        let text: Vec<_> = if height > base {
            caption.encode_utf16().collect()
        } else {
            Vec::new()
        };
        loop {
            face.lfHeight = if height > base { -height } else { original };
            let font = CreateFontIndirectW(&face);
            if font.is_invalid() {
                return Err(E_FAIL.into());
            }
            if height <= base {
                return Ok(font);
            }
            let dc = GetDC(Some(self.hwnd));
            if dc.is_invalid() {
                let _ = DeleteObject(font.into());
                return Err(E_FAIL.into());
            }
            let old = SelectObject(dc, font.into());
            let mut size = SIZE::default();
            let measured =
                !old.is_invalid() && GetTextExtentPoint32W(dc, &text, &mut size).as_bool();
            if !old.is_invalid() {
                SelectObject(dc, old);
            }
            ReleaseDC(Some(self.hwnd), dc);
            if measured && size.cx <= width && size.cy <= room {
                return Ok(font);
            }
            let _ = DeleteObject(font.into());
            let fit =
                (width as f32 / size.cx.max(1) as f32).min(room as f32 / size.cy.max(1) as f32);
            height = if measured {
                ((fit * height as f32) as i32).min(height - 1)
            } else {
                base
            };
        }
    }

    unsafe fn set_font(&self, font: HFONT) {
        let old = self.font.replace(font);
        SendMessageW(
            self.hwnd,
            WM_SETFONT,
            Some(WPARAM(font.0 as usize)),
            Some(LPARAM(1)),
        );
        if !old.is_invalid() {
            let _ = DeleteObject(old.into());
        }
    }

    pub unsafe fn install(&self, view: Viewport, face: &Button, displayed: u64) -> Result<()> {
        self.displayed.set(displayed);
        let r = view.physical(face.area);
        let size = |r: RECT| (r.right - r.left, r.bottom - r.top);
        let key = Some((view.dpi, view.text_scale));
        if self.typography.get() != key
            || (view.text_scale > 1. && size(self.area.get()) != size(r))
        {
            let font = self.fit_font(view, &face.caption, r)?;
            self.typography.set(key);
            self.set_font(font);
        }
        if self.area.replace(r) != r {
            place(self.hwnd, r)?;
        }
        Ok(())
    }
}

impl Drop for PushButton {
    fn drop(&mut self) {
        unsafe {
            let font = self.font.get();
            if !font.is_invalid() {
                SendMessageW(self.hwnd, WM_SETFONT, None, None);
                let _ = DeleteObject(font.into());
            }
        }
    }
}

impl Window {
    pub(super) fn button(&self, hwnd: HWND) -> Option<Rc<PushButton>> {
        self.children
            .borrow()
            .buttons
            .iter()
            .find(|b| b.hwnd == hwnd)
            .cloned()
    }

    pub(super) unsafe fn command(&self, w: WPARAM, l: LPARAM) -> Result<()> {
        let Some(button) = self.button(HWND(l.0 as _)) else {
            return Ok(());
        };
        // These children all have ID zero. Only the sending HWND selects an action.
        if w.0 == BN_CLICKED as usize {
            self.post(Event::Press {
                button: button.id,
                displayed: button.displayed.get(),
            })?;
        } else if w.0 == (BN_SETFOCUS as usize) << 16 {
            self.last.set(button.hwnd);
            self.reveal()?;
        }
        Ok(())
    }

    pub(super) unsafe fn button_key(&self, msg: &MSG) -> Result<bool> {
        if msg.message != WM_KEYDOWN || self.button(msg.hwnd).is_none() {
            return Ok(false);
        }
        if GetFocus() != msg.hwnd {
            return Ok(true);
        }
        match VIRTUAL_KEY(msg.wParam.0 as u16) {
            VK_TAB => self.tab(Some(msg.hwnd), GetKeyState(VK_SHIFT.0.into()) < 0)?,
            VK_RETURN => {
                if msg.lParam.0 & (1 << 30) == 0 {
                    SendMessageW(msg.hwnd, BM_CLICK, None, None);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
