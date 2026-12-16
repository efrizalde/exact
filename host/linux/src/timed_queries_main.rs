#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    exact_linux::desktop::run_timed_queries()
}
#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), String> {
    Err("Linux required".into())
}
