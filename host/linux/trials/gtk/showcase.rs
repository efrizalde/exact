//! Native client of the bundled screen and widget examples (LLP 1231.000 D17).
#[cfg(target_os = "linux")]
#[path = "showcase/client.rs"]
mod client;

#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    client::run()
}
#[cfg(not(target_os = "linux"))]
fn main() {}
