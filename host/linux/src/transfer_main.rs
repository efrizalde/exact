#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    exact_linux::desktop::run::<false, _>(exact_linux_api::Provider::Transfer, |_| Ok(()))
}
#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), String> {
    Err("Linux x86-64 required".into())
}
