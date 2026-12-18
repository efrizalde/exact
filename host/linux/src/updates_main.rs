#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    exact_linux::desktop::updates::run_installed()
}
#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), String> {
    Err("Linux x86-64 required".into())
}
