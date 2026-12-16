//! The scope may outlive this query. It contains no reference to the
//! document, its text, the field window or the TSF context.
use super::*;
use windows::Win32::System::Com::CoTaskMemAlloc;
use windows_core::BSTR;

#[implement(ITfInputScope)]
struct Hint(InputScope);

impl ITfInputScope_Impl for Hint_Impl {
    fn GetInputScopes(&self, out: *mut *mut InputScope, count: *mut u32) -> Result<()> {
        require(!out.is_null() && !count.is_null())?;
        unsafe {
            *count = 0;
            *out = CoTaskMemAlloc(size_of::<InputScope>()).cast();
            if (*out).is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            (*out).write(self.0);
            *count = 1;
        }
        Ok(())
    }

    fn GetPhrase(&self, _: *mut *mut BSTR, _: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetRegularExpression(&self) -> Result<BSTR> {
        Err(E_NOTIMPL.into())
    }

    fn GetSRGS(&self) -> Result<BSTR> {
        Err(E_NOTIMPL.into())
    }

    fn GetXML(&self) -> Result<BSTR> {
        Err(E_NOTIMPL.into())
    }
}

impl Store {
    pub(super) fn request_scope(&self, count: u32, ids: *const GUID, value: bool) -> Result<()> {
        self.pending_scope.take();
        require(count == 0 || !ids.is_null())?;
        if count == 0
            || unsafe { std::slice::from_raw_parts(ids, count as usize) }
                .contains(&GUID_PROP_INPUTSCOPE)
        {
            self.pending_scope.set(Some(value));
        }
        Ok(())
    }

    pub(super) fn attribute(&self, value: bool) -> TS_ATTRVAL {
        let mut attr = TS_ATTRVAL {
            idAttr: GUID_PROP_INPUTSCOPE,
            ..Default::default()
        };
        if value {
            let hint = Hint(self.input_scope);
            let scope: ITfInputScope = hint.into();
            attr.varValue = IUnknown::from(scope).into();
        }
        attr
    }
}
