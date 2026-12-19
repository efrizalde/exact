//! Run a compiled Contract plan in a native window. This trial takes no compiler
//! dependency. Build the plan with contract build --target windows.

#[cfg(windows)]
fn main() -> Result<(), String> {
    // Headless module check: load the dll, bind the plan, print the
    // module identity, exit. No window opens.
    let mut raw = std::env::args_os().skip(1);
    if raw.next().is_some_and(|arg| arg == "--check-module") {
        let dll = raw
            .next()
            .ok_or("usage: exact-windows --check-module <logic.dll> <app.plan>")?;
        let plan_path = raw
            .next()
            .ok_or("usage: exact-windows --check-module <logic.dll> <app.plan>")?;
        let bytes =
            std::fs::read(&plan_path).map_err(|e| format!("cannot read {plan_path:?}: {e}"))?;
        let calls = exact_windows::ModuleCalls::load(std::path::Path::new(&dll), &bytes, None)?;
        println!(
            "native module ok: {} ({})",
            dll.to_string_lossy(),
            calls.app_id().unwrap_or("unknown")
        );
        return Ok(());
    }
    // Headless admission check: decode and admit the plan under
    // the current environment (module/degrade), print, exit.
    let mut raw = std::env::args_os().skip(1);
    if raw.next().is_some_and(|arg| arg == "--check-plan") {
        let plan_path = raw
            .next()
            .ok_or("usage: exact-windows --check-plan <app.plan>")?;
        let bytes =
            std::fs::read(&plan_path).map_err(|e| format!("cannot read {plan_path:?}: {e}"))?;
        exact_windows::Program::decode(&bytes, "/").map_err(|e| format!("{plan_path:?}: {e}"))?;
        println!("plan admitted: {}", plan_path.to_string_lossy());
        return Ok(());
    }
    let mut args = std::env::args_os().skip(1);
    let path = args
        .next()
        .filter(|_| args.len() <= 1)
        .ok_or("usage: exact-windows <app.plan> [url]")?;
    let url = args.next().unwrap_or_else(|| "/".into());
    let url = url.to_str().ok_or("expected a Unicode URL")?;
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {path:?}: {e}"))?;
    let plan = exact_windows::Program::decode(&bytes, url).map_err(|e| format!("{path:?}: {e}"))?;
    exact_windows::run_program(plan)
}

#[cfg(not(windows))]
fn main() -> Result<(), String> {
    Err("run exact-windows on Windows".into())
}
