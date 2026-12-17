use windows::Win32::System::{StationsAndDesktops::*, Threading::*};
use windows_core::{Owned, Result, HSTRING, PCWSTR};

struct Restore(HDESK, Owned<HDESK>, HSTRING);

impl AsRef<HSTRING> for Restore {
    fn as_ref(&self) -> &HSTRING {
        &self.2
    }
}

impl Drop for Restore {
    fn drop(&mut self) {
        unsafe {
            let _ = SetThreadDesktop(self.0);
        }
    }
}

pub fn enter() -> Result<impl Drop + AsRef<HSTRING>> {
    // Keep the focus and pixel checks on a desktop the user never sees.
    let thread = unsafe { GetCurrentThreadId() };
    let prior = unsafe { GetThreadDesktop(thread)? };
    let name = HSTRING::from(format!("ExactReflow{}x{thread}", std::process::id()));
    let desktop = unsafe {
        Owned::new(CreateDesktopW(
            &name,
            PCWSTR::null(),
            None,
            Default::default(),
            DESKTOP_CREATEWINDOW.0
                | DESKTOP_CREATEMENU.0
                | DESKTOP_READOBJECTS.0
                | DESKTOP_WRITEOBJECTS.0,
            None,
        )?)
    };
    let restore = Restore(prior, desktop, name);
    unsafe {
        SetThreadDesktop(*restore.1)?;
        assert_ne!(*restore.1, prior);
        assert_eq!(GetThreadDesktop(thread)?, *restore.1);
    }
    Ok(restore)
}
