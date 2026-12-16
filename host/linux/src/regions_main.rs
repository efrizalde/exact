#[cfg(target_os = "linux")]
mod samples;

#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    samples::installed()
}
#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), String> {
    Err("Linux x86-64 required".into())
}
