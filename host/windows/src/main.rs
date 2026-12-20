//! Run a compiled Contract plan in a native window. This trial takes no compiler
//! dependency. Build the plan with contract build --target windows.
//!
#![cfg_attr(windows, windows_subsystem = "windows")]

//! Double-click path: a bundled exe (plan + logic dll + fonts
//! appended, see bundle.rs) runs its own app with no arguments
//! and no environment. Unbundled, no arguments loads `app.plan`
//! beside the executable, with `koko_logic.dll` beside it as
//! the module. Arguments keep the explicit forms:
//! `exact-windows <app.plan> [url]`, `--check-module`,
//! `--check-plan`, and `--check-bundle` (headless proof that
//! the bundled defaults resolve: extract, admit, load module).

#[cfg(windows)]
fn main() {
    if let Err(error) = run() {
        eprintln!("exact-windows: {error}");
        // A double-clicked exe has no console to read; say it in
        // a dialog instead of vanishing.
        if std::env::args_os().len() <= 1 {
            message_box(&error);
        }
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn message_box(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let title: Vec<u16> = "Koko".encode_utf16().chain([0]).collect();
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// Point the host at the bundle's extracted dll and fonts,
/// unless the environment already chose. Startup is still
/// single-threaded here, so setting variables is sound.
#[cfg(windows)]
fn adopt(bundle: &exact_windows::Bundle) {
    if std::env::var_os("EXACT_WINDOWS_MODULE").is_none_or(|path| path.is_empty()) {
        if let Some(module) = &bundle.module {
            // SAFETY: no other thread reads the environment yet.
            unsafe { std::env::set_var("EXACT_WINDOWS_MODULE", module) };
        }
    }
    if std::env::var_os("EXACT_WINDOWS_FONTS").is_none_or(|path| path.is_empty()) {
        if let Some(fonts) = &bundle.fonts {
            // SAFETY: as above.
            unsafe { std::env::set_var("EXACT_WINDOWS_FONTS", fonts) };
        }
    }
}

#[cfg(windows)]
fn run() -> Result<(), String> {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    match args.first().and_then(|arg| arg.to_str()) {
        // Headless module check: load the dll, bind the plan, print the
        // module identity, exit. No window opens.
        Some("--check-module") => {
            let dll = args
                .get(1)
                .ok_or("usage: exact-windows --check-module <logic.dll> <app.plan>")?;
            let plan_path = args
                .get(2)
                .ok_or("usage: exact-windows --check-module <logic.dll> <app.plan>")?;
            let bytes =
                std::fs::read(plan_path).map_err(|e| format!("cannot read {plan_path:?}: {e}"))?;
            let calls = exact_windows::ModuleCalls::load(std::path::Path::new(dll), &bytes, None)?;
            println!(
                "native module ok: {} ({})",
                dll.to_string_lossy(),
                calls.app_id().unwrap_or("unknown")
            );
            Ok(())
        }
        // Headless admission check: decode and admit the plan under
        // the current environment (module), print, exit.
        Some("--check-plan") => {
            let plan_path = args
                .get(1)
                .ok_or("usage: exact-windows --check-plan <app.plan>")?;
            let bytes =
                std::fs::read(plan_path).map_err(|e| format!("cannot read {plan_path:?}: {e}"))?;
            exact_windows::Program::decode(&bytes, "/")
                .map_err(|e| format!("{plan_path:?}: {e}"))?;
            println!("plan admitted: {}", plan_path.to_string_lossy());
            Ok(())
        }
        // Headless bundle check: the double-click defaults with
        // no window — extract, admit the bundled plan, load the
        // bundled module through its handshake.
        Some("--check-bundle") => {
            let bundle = exact_windows::load_bundle()?
                .ok_or("this exe carries no bundle (plan + dll appended)")?;
            adopt(&bundle);
            exact_windows::Program::decode(&bundle.plan, "/")
                .map_err(|e| format!("bundled plan: {e}"))?;
            let module = bundle
                .module
                .as_deref()
                .ok_or("bundled payload carries no logic dll")?;
            let calls = exact_windows::ModuleCalls::load(module, &bundle.plan, None)?;
            println!(
                "bundle ok: plan {} bytes, module {} ({})",
                bundle.plan.len(),
                module.display(),
                calls.app_id().unwrap_or("unknown")
            );
            Ok(())
        }
        Some(_) => {
            if args.len() > 2 {
                return Err("usage: exact-windows <app.plan> [url]".into());
            }
            let path = &args[0];
            let url = args.get(1).map_or("/", |url| url.to_str().unwrap_or("/"));
            if args.get(1).is_some_and(|url| url.to_str().is_none()) {
                return Err("expected a Unicode URL".into());
            }
            let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path:?}: {e}"))?;
            let plan = exact_windows::Program::decode(&bytes, url)
                .map_err(|e| format!("{path:?}: {e}"))?;
            exact_windows::run_program(plan)
        }
        // No arguments: the double-click. Bundled app first,
        // then app.plan beside the executable.
        None => {
            if let Some(bundle) = exact_windows::load_bundle()? {
                adopt(&bundle);
                let plan = exact_windows::Program::decode(&bundle.plan, "/")
                    .map_err(|e| format!("bundled plan: {e}"))?;
                return exact_windows::run_program(plan);
            }
            let beside = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|dir| dir.join("app.plan")))
                .filter(|path| path.is_file());
            match beside {
                Some(path) => {
                    let bytes =
                        std::fs::read(&path).map_err(|e| format!("cannot read {path:?}: {e}"))?;
                    let plan = exact_windows::Program::decode(&bytes, "/")
                        .map_err(|e| format!("{path:?}: {e}"))?;
                    exact_windows::run_program(plan)
                }
                None => Err("no app to run: this exe carries no bundle and no app.plan \
                     sits beside it"
                    .into()),
            }
        }
    }
}

#[cfg(not(windows))]
fn main() -> Result<(), String> {
    Err("run exact-windows on Windows".into())
}
