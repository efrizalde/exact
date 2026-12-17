#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    exact_linux::desktop::run::<false, _>(
        exact_linux_api::Provider::LocalCommands,
        exact_linux::local::Local::launch,
    )
}
#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), String> {
    Err("Linux x86-64 required".into())
}
