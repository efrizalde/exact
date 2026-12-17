//! Only the authored label and window identity cross the UIA boundary.
use windows::Win32::{
    Foundation::*,
    System::Variant::VARIANT,
    UI::{Accessibility::*, WindowsAndMessaging::*},
};
use windows_core::{implement, IUnknown, IUnknownImpl, Interface, Result, BOOL, BSTR, PCWSTR};

#[implement(IRawElementProviderSimple, IValueProvider)]
struct Provider {
    hwnd: HWND,
    label: String,
}

impl IRawElementProviderSimple_Impl for Provider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }
    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        if id == UIA_ValuePatternId {
            self.to_interface::<IValueProvider>().cast()
        } else {
            Err(E_NOINTERFACE.into())
        }
    }
    #[allow(non_upper_case_globals)]
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match id {
            UIA_ControlTypePropertyId => UIA_EditControlTypeId.0.into(),
            UIA_IsPasswordPropertyId
            | UIA_IsKeyboardFocusablePropertyId
            | UIA_IsControlElementPropertyId
            | UIA_IsContentElementPropertyId => true.into(),
            UIA_IsOffscreenPropertyId => {
                exact_windows_editor::tsf::field_offscreen(self.hwnd)?.into()
            }
            UIA_NamePropertyId => self.label.as_str().into(),
            UIA_ValueValuePropertyId => return Err(E_ACCESSDENIED.into()),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        unsafe { UiaHostProviderFromHwnd(self.hwnd) }
    }
}

impl IValueProvider_Impl for Provider_Impl {
    fn Value(&self) -> Result<BSTR> {
        Err(E_ACCESSDENIED.into())
    }
    fn SetValue(&self, _: &PCWSTR) -> Result<()> {
        Err(E_ACCESSDENIED.into())
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }
}

pub struct Element {
    hwnd: HWND,
    provider: IRawElementProviderSimple,
}

impl Element {
    pub fn new(hwnd: HWND, label: String) -> Self {
        Self {
            hwnd,
            provider: Provider { hwnd, label }.into(),
        }
    }

    pub fn message(&self, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_GETOBJECT if l.0 as i32 == UiaRootObjectId => {
                Some(unsafe { UiaReturnRawElementProvider(self.hwnd, w, l, &self.provider) })
            }
            WM_COPY | WM_CUT | WM_UNDO => Some(LRESULT(0)),
            _ => None,
        }
    }

    pub fn provider(&self) -> &IRawElementProviderSimple {
        &self.provider
    }
}

impl Drop for Element {
    fn drop(&mut self) {
        unsafe {
            let _ = UiaDisconnectProvider(&self.provider);
        }
    }
}
