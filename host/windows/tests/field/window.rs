use windows::{
    core::{w, Result},
    Win32::{
        Foundation::*,
        Graphics::Gdi::UpdateWindow,
        System::Com::*,
        UI::{Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
    },
};

pub(crate) struct Window(pub(crate) HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
            CoUninitialize();
        }
    }
}

pub(crate) fn window() -> Result<Window> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        match CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("Exact note"),
            WS_OVERLAPPEDWINDOW,
            40,
            40,
            540,
            180,
            None,
            None,
            None,
            None,
        ) {
            Ok(hwnd) => Ok(Window(hwnd)),
            Err(error) => {
                CoUninitialize();
                Err(error)
            }
        }
    }
}

pub(crate) fn show(hwnd: HWND) -> Result<()> {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        UpdateWindow(hwnd).ok()?;
    }
    Ok(())
}
