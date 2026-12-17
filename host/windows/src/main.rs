//! Run a compiled Contract plan in a native window. This trial takes no compiler
//! dependency. Build the plan with contract build --target windows.

#[cfg(windows)]
fn main() -> Result<(), String> {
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
