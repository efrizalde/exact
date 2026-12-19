//! The window owns the STA. Each successful activation and push is paired
//! with its inverse even if a later step fails.
use super::{conversion::Watch, EditTarget, Store};
use std::cell::Cell;
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    UI::TextServices::*,
};
use windows_core::{ComObject, Interface, Result};

struct Active(ITfThreadMgr);

impl Drop for Active {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Deactivate();
        }
    }
}

pub struct Binding {
    watch: Option<Watch>,
    manager: ITfDocumentMgr,
    context: ITfContext,
    keys: ITfKeystrokeMgr,
    cookie: u32,
    client: u32,
    active: Active,
    store: ComObject<Store>,
    high: PendingChar,
}

impl Binding {
    pub fn focus(store: &ComObject<Store>) -> Result<Self> {
        unsafe {
            let thread: ITfThreadMgr =
                CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
            let client = thread.Activate()?;
            let active = Active(thread);
            let keys = active.0.cast()?;
            let manager = active.0.CreateDocumentMgr()?;
            let mut context = None;
            let mut cookie = 0;
            manager.CreateContext(
                client,
                0,
                &store.to_interface::<ITextStoreACP>(),
                &mut context,
                &mut cookie,
            )?;
            let context = context.ok_or(windows::Win32::Foundation::E_UNEXPECTED)?;
            manager.Push(&context)?;
            let mut binding = Binding {
                watch: None,
                manager,
                context,
                keys,
                cookie,
                client,
                active,
                store: store.clone(),
                high: Cell::new(None),
            };
            binding.watch = Some(Watch::new(&binding.context, store)?);
            binding.active.0.SetFocus(&binding.manager)?;
            Ok(binding)
        }
    }

    /// Ask TSF about the exact selection. A provider can offer a larger word
    /// or return success without a range. Neither authorizes a replacement.
    /// Recheck focus and selection before invoking the result immediately.
    pub fn reconversion(&self) -> Option<impl FnOnce() -> Result<()> + '_> {
        if self.store.is_read_only() {
            return None;
        }
        let selection = self.store.edit_target()?.selection;
        if selection.is_empty() {
            return None;
        }
        unsafe {
            let provider = self
                .active
                .0
                .GetFunctionProvider(&GUID_SYSTEM_FUNCTIONPROVIDER)
                .ok()?;
            let function: ITfFnReconversion = provider
                .GetFunction(&windows_core::GUID::zeroed(), &ITfFnReconversion::IID)
                .ok()?
                .cast()
                .ok()?;
            let range = self.context.GetStart(self.cookie).ok()?;
            range
                .cast::<ITfRangeACP>()
                .ok()?
                .SetExtent(selection.start as i32, selection.len() as i32)
                .ok()?;
            let mut offered = None;
            let mut allowed = windows_core::BOOL::default();
            function
                .QueryRange(&range, &mut offered, &mut allowed)
                .ok()?;
            let offered = offered?;
            if !allowed.as_bool() || super::extent(&offered).ok()? != selection {
                return None;
            }
            Some(move || function.Reconvert(&offered))
        }
    }

    pub fn context(&self) -> &ITfContext {
        &self.context
    }

    pub fn client(&self) -> u32 {
        self.client
    }

    /// WM_CHAR delivers one UTF-16 unit at a time. Keep the pending high
    /// surrogate with this focus binding so it cannot reach the next field.
    pub fn character(&self, unit: u16) -> Result<bool> {
        self.repeated_character(unit, 1)
    }

    pub fn repeated_character(&self, unit: u16, count: u16) -> Result<bool> {
        if self.store.is_read_only() {
            return Ok(false);
        }
        let Some(ch) = character(&self.high, unit, &self.store) else {
            return Ok(false);
        };
        self.store.insert_repeated(ch, count, super::Kind::Typing)?;
        Ok(true)
    }

    /// Offer WM_KEYDOWN and WM_KEYUP to TSF before TranslateMessage.
    pub fn key(&self, down: bool, w: WPARAM, l: LPARAM) -> Result<bool> {
        if self.store.is_read_only() {
            return Ok(false);
        }
        unsafe {
            Ok(if down {
                self.keys.TestKeyDown(w, l)?.as_bool() && self.keys.KeyDown(w, l)?.as_bool()
            } else {
                self.keys.TestKeyUp(w, l)?.as_bool() && self.keys.KeyUp(w, l)?.as_bool()
            })
        }
    }
}

impl Drop for Binding {
    fn drop(&mut self) {
        self.watch.take();
        self.store.target.take();
        self.store.stop_group();
        unsafe {
            let _ = self.manager.Pop(TF_POPF_ALL);
        }
    }
}

pub type PendingChar = Cell<Option<(u16, EditTarget)>>;

/// A supplementary character belongs to the selection that received
/// its first unit. A service can change that selection between messages.
pub fn character(pending: &PendingChar, unit: u16, store: &Store) -> Option<char> {
    let high = pending.take();
    match unit {
        0..=31 | 127 => None,
        0xd800..=0xdbff => {
            pending.set(Some((unit, store.input_target())));
            None
        }
        0xdc00..=0xdfff => {
            let (first, _) = high.filter(|(_, at)| *at == store.input_target())?;
            char::decode_utf16([first, unit]).next()?.ok()
        }
        _ => char::from_u32(unit.into()),
    }
}
