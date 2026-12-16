#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    exact_linux::desktop::run_facts(exact_linux_api::Provider::Facts)
}
#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), String> {
    Err("Linux required".into())
}
