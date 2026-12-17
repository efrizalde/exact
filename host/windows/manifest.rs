// The test executables need the same Windows compatibility settings as the
// app. They affect even the word boundaries a system control reports.
pub fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let input = if env!("CARGO_PKG_NAME") == "exact-windows" {
            "Exact.manifest"
        } else {
            "../Exact.manifest"
        };
        println!("cargo:rerun-if-changed={input}");
        let path = std::path::absolute(input).expect("Windows application manifest");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", path.display());
    }
}
