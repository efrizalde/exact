//! Secure focus never gives TSF a document containing the password.
use super::Password;
use exact_windows_editor::tsf::{character, Line, PendingChar, Store};
use std::cell::Cell;
use windows::Win32::{
    Foundation::*,
    System::{
        Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
        Variant::VARIANT,
    },
    UI::{
        Input::{Ime::*, KeyboardAndMouse::GetFocus},
        TextServices::*,
    },
};
use windows_core::{ComObject, Error, Interface, Result, GUID};

const DISABLED: [GUID; 2] = [
    GUID_COMPARTMENT_KEYBOARD_DISABLED,
    GUID_COMPARTMENT_EMPTYCONTEXT,
];

fn denied(reason: &str) -> Error {
    Error::new(E_ACCESSDENIED, reason)
}

struct Active(ITfThreadMgr);

impl Drop for Active {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Deactivate();
        }
    }
}

// A successful COM call may return a null previous document. windows-rs
// represents that result as an empty error. Preserve real failures.
fn optional<T>(value: Result<T>) -> Result<Option<T>> {
    match value {
        Err(e) if e.code() == S_OK => Ok(None),
        other => other.map(Some),
    }
}

pub struct Focus {
    hwnd: HWND,
    previous: Option<ITfDocumentMgr>,
    associated: Option<ITfDocumentMgr>,
    legacy: HIMC,
    empty: ITfDocumentMgr,
    context: ITfContext,
    active: Active,
    high: PendingChar,
}

impl Focus {
    /// The window owns the STA. Drop this guard before handing focus to
    /// the next field or destroying the window.
    pub fn acquire(hwnd: HWND) -> Result<Self> {
        unsafe {
            if hwnd.is_invalid() || GetFocus() != hwnd {
                return Err(denied("Password window needs keyboard focus"));
            }
            let thread: ITfThreadMgr =
                CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
            let client = thread.Activate()?;
            let active = Active(thread);
            let empty = active.0.CreateDocumentMgr()?;
            // Windows may populate a context on first focus. Supply our
            // own context with no text store and disable it before focus.
            let mut context = None;
            let mut cookie = 0;
            empty.CreateContext(client, 0, None, &mut context, &mut cookie)?;
            let context = context.ok_or(E_UNEXPECTED)?;
            let compartments: ITfCompartmentMgr = context.cast()?;
            for key in DISABLED {
                compartments
                    .GetCompartment(&key)?
                    .SetValue(client, &VARIANT::from(1i32))?;
            }
            let previous = optional(active.0.GetFocus())?;
            let associated = optional(active.0.AssociateFocus(hwnd, None))?;
            let legacy = ImmAssociateContext(hwnd, HIMC::default());
            let guard = Self {
                hwnd,
                previous,
                associated,
                legacy,
                empty,
                context,
                active,
                high: Cell::default(),
            };
            guard.empty.Push(&guard.context)?;
            guard.active.0.SetFocus(&guard.empty)?;
            guard.check()?;
            Ok(guard)
        }
    }

    /// Recheck the secure input associations around a clipboard read.
    pub fn check(&self) -> Result<()> {
        unsafe {
            let input = ImmGetContext(self.hwnd);
            if !input.is_invalid() {
                let _ = ImmReleaseContext(self.hwnd, input);
                return Err(denied("IMM32 input context is still attached"));
            }
            if GetFocus() != self.hwnd {
                return Err(denied("Password window lost keyboard focus"));
            }
            if optional(self.active.0.GetFocus())?.as_ref() != Some(&self.empty) {
                return Err(denied("Another TSF document has focus"));
            }
            if optional(self.empty.GetTop())?.as_ref() != Some(&self.context) {
                return Err(denied("Another TSF context is active"));
            }
            let compartments: ITfCompartmentMgr = self.context.cast()?;
            for key in DISABLED {
                let value = compartments.GetCompartment(&key)?.GetValue()?;
                if i32::try_from(&value)? == 0 {
                    return Err(denied("TSF input was enabled"));
                }
            }
        }
        Ok(())
    }

    pub fn character(&self, unit: u16, mask: &Store) -> Result<Option<char>> {
        if let Err(error) = self.check() {
            self.high.set(None);
            return Err(error);
        }
        Ok(character(&self.high, unit, mask))
    }

    pub fn paint(&self, password: &Password, line: &Line, rect: RECT, dpi: u32) -> Result<()> {
        let store = password.display(self.hwnd)?;
        line.paint(&store, rect, dpi)
    }
}

impl Password {
    /// Only bullets are copied into the object used for painting and navigation.
    pub fn display(&self, hwnd: HWND) -> Result<ComObject<Store>> {
        let mask = self.mask();
        let mut display = self
            .document
            .projection(&mask.text)
            .map_err(|_| E_INVALIDARG)?;
        display.select(mask.selection).map_err(|_| E_INVALIDARG)?;
        Ok(Store::new(hwnd, display))
    }
}

impl Drop for Focus {
    fn drop(&mut self) {
        unsafe {
            let thread = &self.active.0;
            ImmAssociateContext(self.hwnd, self.legacy);
            let _ = thread.AssociateFocus(self.hwnd, self.associated.as_ref());
            if thread.GetFocus().as_ref().ok() == Some(&self.empty) {
                if let Some(previous) = &self.previous {
                    let _ = thread.SetFocus(previous);
                }
            }
            let _ = self.empty.Pop(TF_POPF_ALL);
        }
    }
}
