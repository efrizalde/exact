//! Native builds compile the hardware tally's HLSL once (LLP 1197 D4).
#[cfg(all(windows, feature = "quads"))]
#[path = "src/win32/compiler.rs"]
mod compiler;

mod manifest;

fn main() {
    manifest::main();
    println!("cargo:rustc-check-cfg=cfg(exact_baked_quads)");
    println!("cargo:rerun-if-changed=src/win32/quads.hlsl");
    #[cfg(all(windows, feature = "quads"))]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let (vertex, pixel) = compiler::programs().expect("compile the Win32 tally shaders");
        std::fs::write(out.join("vertex.dxbc"), vertex).expect("write the vertex shader");
        std::fs::write(out.join("pixel.dxbc"), pixel).expect("write the pixel shader");
        println!("cargo:rustc-cfg=exact_baked_quads");
    }
}
