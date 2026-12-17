//! Only ordinary fields give automation clients access to the store.
mod range;
use super::*;
use windows::Win32::{System::Variant::VARIANT, UI::Accessibility::*};
use windows_core::{implement, IUnknown, IUnknownImpl, Interface, BOOL, BSTR, HRESULT};

// The store and its text service callbacks live in the window's STA.
#[implement(
    IRawElementProviderSimple,
    IValueProvider,
    ITextProvider2,
    ITextEditProvider,
    Agile = false
)]
struct Provider {
    hwnd: HWND,
    label: String,
    help: Option<String>,
    node: u32,
    store: RefCell<Option<ComObject<Store>>>,
    writing: Cell<bool>,
    multiline: bool,
}

impl Provider {
    fn has_keyboard_focus(&self) -> bool {
        // The window thread can retain focus on an inactive desktop.
        unsafe {
            let foreground = GetForegroundWindow();
            !foreground.is_invalid()
                && GetFocus() == self.hwnd
                && GetAncestor(self.hwnd, GA_ROOT) == foreground
        }
    }

    fn live(&self) -> Result<ComObject<Store>> {
        self.store
            .borrow()
            .clone()
            .ok_or_else(|| HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into())
    }
}

impl IRawElementProviderSimple_Impl for Provider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        if id == UIA_TextPatternId || id == UIA_TextPattern2Id {
            self.to_interface::<ITextProvider2>().cast()
        } else if id == UIA_TextEditPatternId {
            self.to_interface::<ITextEditProvider>().cast()
        } else if id == UIA_ValuePatternId && !self.multiline {
            self.to_interface::<IValueProvider>().cast()
        } else {
            Err(E_NOINTERFACE.into())
        }
    }

    #[allow(non_upper_case_globals)]
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match id {
            UIA_ControlTypePropertyId if self.multiline => UIA_DocumentControlTypeId.0.into(),
            UIA_ControlTypePropertyId => UIA_EditControlTypeId.0.into(),
            UIA_IsKeyboardFocusablePropertyId
            | UIA_IsControlElementPropertyId
            | UIA_IsContentElementPropertyId => true.into(),
            UIA_HasKeyboardFocusPropertyId => self.has_keyboard_focus().into(),
            UIA_IsPasswordPropertyId => false.into(),
            UIA_ValueIsReadOnlyPropertyId if !self.multiline => self.live()?.is_read_only().into(),
            UIA_IsOffscreenPropertyId => {
                exact_windows_editor::tsf::field_offscreen(self.hwnd)?.into()
            }
            UIA_NamePropertyId => self.label.as_str().into(),
            UIA_HelpTextPropertyId => self.help.as_deref().unwrap_or_default().into(),
            UIA_AutomationIdPropertyId => self.node.to_string().as_str().into(),
            UIA_ValueValuePropertyId if !self.multiline => self.Value()?.into(),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        unsafe { UiaHostProviderFromHwnd(self.hwnd) }
    }
}

impl IValueProvider_Impl for Provider_Impl {
    fn Value(&self) -> Result<BSTR> {
        if self.multiline {
            return Err(E_NOINTERFACE.into());
        }
        Ok(self.live()?.value()?.into())
    }

    fn SetValue(&self, value: &PCWSTR) -> Result<()> {
        if self.multiline {
            return Err(E_NOINTERFACE.into());
        }
        let store = self.live()?;
        if store.is_read_only() {
            return Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into());
        }
        if value.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let text = unsafe { value.to_string() }.map_err(|_| E_INVALIDARG)?;
        if self.writing.replace(true) {
            return Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into());
        }
        let result = store.set_value(&text);
        self.writing.set(false);
        result?;
        // WM_PAINT drains splices even when the field does not have focus.
        unsafe { InvalidateRect(Some(self.hwnd), None, false).ok() }
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(self.live()?.is_read_only().into())
    }
}

pub(super) struct Access {
    provider: ComObject<Provider>,
    previous: Cell<VARIANT>,
    selection: Cell<(usize, usize, usize)>,
    target: RefCell<Option<std::ops::Range<usize>>>,
}

#[cfg(test)]
impl Control {
    pub(in crate::desktop) fn automation(&self) -> IRawElementProviderSimple {
        self.access.as_ref().unwrap().provider.to_interface()
    }
}

impl Access {
    pub fn new(hwnd: HWND, face: &Face, store: ComObject<Store>) -> Self {
        Self {
            provider: ComObject::new(Provider {
                hwnd,
                label: face.label.clone(),
                help: face.placeholder.as_ref().map(|(text, _)| text.clone()),
                node: face.field.node,
                store: RefCell::new(Some(store)),
                writing: Cell::default(),
                multiline: face.multiline,
            }),
            previous: Cell::default(),
            selection: Cell::default(),
            target: RefCell::default(),
        }
    }

    pub fn message(&self, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        if l.0 as i32 != UiaRootObjectId {
            return None;
        }
        let provider = self.provider.to_interface::<IRawElementProviderSimple>();
        if let Ok(store) = self.provider.live() {
            store.observe_compositions();
        }
        if let Ok(value) = self.provider.Value() {
            self.previous.set(value.into());
        }
        Some(unsafe { UiaReturnRawElementProvider(self.provider.hwnd, w, l, &provider) })
    }

    pub fn composition(&self, store: &Store) {
        use exact_windows_editor::tsf::CompositionEvent;
        let events = store.take_composition_events();
        let target = store.conversion_target();
        let moved = self.target.replace(target.clone()) != target;
        if (events.is_empty() && !moved) || !unsafe { UiaClientsAreListening() }.as_bool() {
            return;
        }
        let provider = self.provider.to_interface::<IRawElementProviderSimple>();
        for event in events {
            let (kind, text) = match event {
                CompositionEvent::Changed(text) => (TextEditChangeType_Composition, text),
                CompositionEvent::Finalized(text) => {
                    (TextEditChangeType_CompositionFinalized, text)
                }
            };
            let _ = range::notify(&provider, kind, &text);
        }
        if moved {
            unsafe {
                let _ =
                    UiaRaiseAutomationEvent(&provider, UIA_TextEdit_ConversionTargetChangedEventId);
            }
        }
    }

    pub fn selection_changed(&self, store: &Store) {
        if let Some((range, active)) = store.painted_selection() {
            let next = (range.start, range.end, active);
            if self.selection.replace(next) != next && unsafe { UiaClientsAreListening() }.as_bool()
            {
                let provider = self.provider.to_interface::<IRawElementProviderSimple>();
                unsafe {
                    let _ =
                        UiaRaiseAutomationEvent(&provider, UIA_Text_TextSelectionChangedEventId);
                }
            }
        }
    }

    pub fn changed(&self) {
        if !unsafe { UiaClientsAreListening() }.as_bool() {
            self.previous.take();
            return;
        }
        let provider = self.provider.to_interface::<IRawElementProviderSimple>();
        unsafe {
            let _ = UiaRaiseAutomationEvent(&provider, UIA_Text_TextChangedEventId);
        }
        if let Ok(value) = self.provider.Value() {
            let new = VARIANT::from(value);
            let old = self.previous.replace(new.clone());
            unsafe {
                let _ = UiaRaiseAutomationPropertyChangedEvent(
                    &provider,
                    UIA_ValueValuePropertyId,
                    &old,
                    &new,
                );
            }
        }
    }
}

impl Drop for Access {
    fn drop(&mut self) {
        self.provider.store.take();
        let provider = self.provider.to_interface::<IRawElementProviderSimple>();
        unsafe {
            let _ = UiaDisconnectProvider(&provider);
        }
    }
}
