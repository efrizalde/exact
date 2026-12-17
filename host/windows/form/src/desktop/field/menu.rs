use super::*;
use windows::Win32::{
    Globalization::{ISpellCheckerFactory, LCIDToLocaleName, SpellCheckerFactory},
    System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
};
use windows_core::{Owned, PWSTR};

const REDO: u32 = 1;
const SELECT_ALL: u32 = 2;
const RECONVERT: u32 = 3;
const SUGGESTION: u32 = 0x1000;

unsafe fn suggestions(store: &Store) -> Result<Vec<String>> {
    let mut words = Vec::new();
    if !(1..=64).contains(&store.selection().len()) {
        return Ok(words);
    }
    let word = store.selected_text()?;
    if !word.chars().any(char::is_alphabetic)
        || !word
            .chars()
            .all(|c| c.is_alphabetic() || matches!(c, '\'' | '’' | '-'))
    {
        return Ok(words);
    }
    let language = GetKeyboardLayout(0).0 as u32 & 0xffff;
    let mut locale = [0; 85];
    if LCIDToLocaleName(language, Some(&mut locale), 0) == 0 {
        return Ok(words);
    }
    let factory: ISpellCheckerFactory =
        CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER)?;
    let checker = factory.CreateSpellChecker(PCWSTR(locale.as_ptr()))?;
    let input: Vec<_> = word.encode_utf16().chain([0]).collect();
    let values = checker.Suggest(PCWSTR(input.as_ptr()))?;
    for _ in 0..5 {
        let mut item = [PWSTR::null()];
        if values.Next(&mut item, None) != S_OK || item[0].is_null() {
            break;
        }
        let value = item[0].to_string();
        CoTaskMemFree(Some(item[0].0.cast()));
        let Ok(value) = value else { continue };
        if !value.is_empty()
            && value != word
            && !value.contains(char::is_control)
            && !words.contains(&value)
            && store.replacement_fits(&value)
        {
            words.push(value);
        }
    }
    Ok(words)
}

unsafe fn build(
    store: &Store,
    private: bool,
    reconvert: bool,
    words: &[String],
) -> Result<Owned<HMENU>> {
    let menu = Owned::new(CreatePopupMenu()?);
    let add = |id: u32, label, enabled| {
        let flags = if enabled { MF_ENABLED } else { MF_GRAYED };
        AppendMenuW(*menu, flags, id as usize, label)
    };
    let separator = || AppendMenuW(*menu, MF_SEPARATOR, 0, None);
    let selected = !store.selection().is_empty();
    let writable = !store.is_read_only();
    if !private {
        for (i, word) in words.iter().enumerate() {
            let label: Vec<_> = word.replace('&', "&&").encode_utf16().chain([0]).collect();
            add(SUGGESTION + i as u32, PCWSTR(label.as_ptr()), true)?;
        }
        if !words.is_empty() {
            separator()?;
        }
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
        if window.closing() || GetFocus() != self.hwnd {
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
            !window.closing()
                && GetFocus() == self.hwnd
                && binding.upgrade().is_some_and(|a| self.still_active(&a))
                && std::ptr::eq(self.store().as_ref(), store.as_ref())
                && store.edit_target().as_ref() == Some(&target)
        };
        // Drop the service and its range before entering the nested menu loop.
        let reconvert = matches!(binding.upgrade().as_deref(),
            Some(Active::Plain(text)) if text.reconversion().is_some());
        if !current() {
            return Ok(());
        }
        let private = self.private.is_some();
        let words = if self.spellcheck && !private && !store.is_read_only() {
            suggestions(&store).unwrap_or_default()
        } else {
            Vec::new()
        };
        let menu = build(&store, private, reconvert, &words)?;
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
                if !window.closing() && GetFocus() == self.hwnd {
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
            SUGGESTION.. => {
                if let Some(word) = words.get((command - SUGGESTION) as usize) {
                    store.insert(word)?;
                    self.flush(window)?;
                    self.paint()?;
                }
            }
            _ => (),
        }
        Ok(())
    }
}
