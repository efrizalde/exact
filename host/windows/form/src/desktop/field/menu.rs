use super::*;
use windows_core::Owned;

const REDO: u32 = 1;
const SELECT_ALL: u32 = 2;
const RECONVERT: u32 = 3;

unsafe fn build(store: &Store, private: bool, reconvert: bool) -> Result<Owned<HMENU>> {
    let menu = Owned::new(CreatePopupMenu()?);
    let add = |id: u32, label, enabled| {
        let flags = if enabled { MF_ENABLED } else { MF_GRAYED };
        AppendMenuW(*menu, flags, id as usize, label)
    };
    let separator = || AppendMenuW(*menu, MF_SEPARATOR, 0, None);
    let selected = !store.selection().is_empty();
    let writable = !store.is_read_only();
    if !private {
        let (undo, redo) = store.history_steps();
        add(WM_UNDO, w!("&Undo\tCtrl+Z"), undo)?;
        add(REDO, w!("&Redo\tCtrl+Y"), redo)?;
        separator()?;
        add(WM_CUT, w!("Cu&t\tCtrl+X"), writable && selected)?;
        add(WM_COPY, w!("&Copy\tCtrl+C"), selected)?;
    }
    add(
        WM_PASTE,
        w!("&Paste\tCtrl+V"),
        writable && clipboard::has_text(),
    )?;
    add(WM_CLEAR, w!("&Delete\tDel"), writable && selected)?;
    separator()?;
    add(
        SELECT_ALL,
        w!("Select &All\tCtrl+A"),
        store.can_select_all(),
    )?;
    if !private && reconvert {
        separator()?;
        add(RECONVERT, w!("Reco&nvert"), true)?;
    }
    Ok(menu)
}

impl Control {
    unsafe fn menu_anchor(&self, store: &Store, param: LPARAM) -> Result<POINT> {
        if param.0 as u32 != u32::MAX {
            let point = POINT {
                x: param.0 as i16 as i32,
                y: (param.0 >> 16) as i16 as i32,
            };
            let motion = Motion::ScreenPoint(point);
            let selected = match store.selected_at(point) {
                Err(e) if e.code() == TS_E_NOLAYOUT => {
                    self.draw(Draw::Navigate(motion))?;
                    store.selected_at(point)?
                }
                other => other?,
            };
            if !selected {
                self.navigate(motion, false, 1)?;
                self.paint()?;
            }
            return Ok(point);
        }

        if let Ok(bounds) = store.selection_bounds() {
            if bounds.right > bounds.left {
                return Ok(POINT {
                    x: bounds.left,
                    y: bounds.bottom,
                });
            }
        }
        let rect = store.owned_caret()?.unwrap_or_default();
        let mut point = POINT {
            x: rect.left,
            y: rect.bottom,
        };
        ClientToScreen(self.hwnd, &mut point).ok()?;
        Ok(point)
    }

    pub(in crate::desktop) unsafe fn menu_with(
        &self,
        window: &Window,
        param: LPARAM,
        pick: impl FnOnce(HMENU, POINT) -> u32,
    ) -> Result<()> {
        if param.0 as u32 != u32::MAX {
            let _ = SetFocus(Some(self.hwnd));
        }
        if window.closing.get() || GetFocus() != self.hwnd {
            return Ok(());
        }
        self.resume(window, true)?;
        let store = self.store();
        if store.edit_target().is_none() {
            return Ok(());
        }
        store.stop_group();
        let point = self.menu_anchor(&store, param)?;
        let Some(target) = store.edit_target() else {
            return Ok(());
        };
        // A nested menu loop can deliver a focus change. Let blur release TSF.
        let Some(binding) = self.active.borrow().as_ref().map(Rc::downgrade) else {
            return Ok(());
        };
        let current = || {
            !window.closing.get()
                && GetFocus() == self.hwnd
                && binding.upgrade().is_some_and(|a| self.still_active(&a))
                && std::ptr::eq(self.store().as_ref(), store.as_ref())
                && store.edit_target().as_ref() == Some(&target)
        };
        // Drop the service and its range before entering the nested menu loop.
        let reconvert = matches!(binding.upgrade().as_deref(),
            Some(Active::Plain(text)) if text.reconversion().is_some());
        let menu = build(&store, self.private.is_some(), reconvert)?;
        if !current() {
            return Ok(());
        }
        let command = pick(*menu, point);
        if command == 0
            || !current()
            || GetMenuState(*menu, command, MF_BYCOMMAND) & (MF_GRAYED | MF_DISABLED).0 != 0
        {
            return Ok(());
        }
        match command {
            RECONVERT => {
                let active = binding.upgrade();
                let Some(Active::Plain(text)) = active.as_deref() else {
                    return Ok(());
                };
                let Some(convert) = text.reconversion().filter(|_| current()) else {
                    return Ok(());
                };
                if convert().is_err() {
                    let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONWARNING);
                }
                if !window.closing.get() && GetFocus() == self.hwnd {
                    self.flush(window)?;
                    self.paint()?;
                }
            }
            WM_UNDO | REDO => {
                self.history(window, command == REDO)?;
            }
            WM_CUT | WM_COPY | WM_PASTE | WM_CLEAR => self.transfer(window, command)?,
            SELECT_ALL => {
                self.navigate(Motion::SelectAll, false, 1)?;
                self.paint()?;
            }
            _ => (),
        }
        Ok(())
    }
}
