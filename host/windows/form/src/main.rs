#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(any(windows, test))]
mod delivery;
#[cfg(windows)]
mod desktop;

#[cfg(windows)]
fn launch() -> Result<(), String> {
    use exact_windows_form::FormPlan;

    let mut args = std::env::args_os().skip(1);
    let plan = match args.next() {
        None => FormPlan::profile()?,
        Some(path) if args.len() == 0 => {
            let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {path:?}: {e}"))?;
            FormPlan::decode(&bytes)?
        }
        _ => return Err("usage: exact-windows-form [form.plan]".into()),
    };
    unsafe {
        exact_windows::with_window(Some(desktop::root), |hwnd| {
            desktop::run(windows::Win32::Foundation::HWND(hwnd), plan)
        })
    }
}

#[cfg(windows)]
fn main() -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    use windows_core::{w, PCWSTR};

    launch().inspect_err(|error| {
        let message: Vec<_> = error.encode_utf16().chain([0]).collect();
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(message.as_ptr()),
                w!("Exact form error"),
                MB_ICONERROR,
            );
        }
    })
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Run the form on Windows.");
}
