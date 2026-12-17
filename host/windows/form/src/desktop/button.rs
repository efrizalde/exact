//! Keep one native button for the lifetime of each fixed press target.
use super::*;
use exact_windows_form::ButtonId;
use windows_core::PCWSTR;

pub(super) struct PushButton {
    pub hwnd: HWND,
    pub id: ButtonId,
    displayed: Cell<u64>,
    area: Cell<RECT>,
    font: Cell<HFONT>,
    dpi: Cell<u32>,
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
            dpi: Cell::default(),
        })
    }

    pub unsafe fn set_font(&self, dpi: u32) -> Result<()> {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            metrics.cbSize,
            Some((&raw mut metrics).cast()),
            0,
            dpi,
        )?;
        let font = CreateFontIndirectW(&metrics.lfMessageFont);
        if font.is_invalid() {
            return Err(E_FAIL.into());
        }
        self.dpi.set(dpi);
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
        Ok(())
    }

    pub unsafe fn install(&self, view: Viewport, area: Rect, displayed: u64) -> Result<()> {
        self.displayed.set(displayed);
        if self.dpi.get() != view.dpi {
            self.set_font(view.dpi)?;
        }
        let r = view.physical(area);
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

    pub(super) fn command(&self, w: WPARAM, l: LPARAM) -> Result<()> {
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
