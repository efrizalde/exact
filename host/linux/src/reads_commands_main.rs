#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    exact_linux::desktop::data::reads::<false, false>()
}
#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), String> {
    Err("Linux x86-64 required".into())
}
