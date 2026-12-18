//! Compile the panel's BDF font into a constant glyph table, so that no binary parses a
//! font at launch (P18). A glyph is its advance and one 16-bit row per line of the cell,
//! bit 15 the leftmost pixel.

use std::fmt::Write;

const FONT: &str = "fonts/born2bsportyv2-16.bdf";

fn main() {
    #[cfg(feature = "desktop")]
    if std::env::var("TARGET").as_deref() == Ok("x86_64-unknown-linux-gnu") {
        println!("cargo:rustc-link-arg-bins=-Wl,-z,pack-relative-relocs");
    }
    println!("cargo:rerun-if-changed={FONT}");
    let text = std::fs::read_to_string(FONT).expect("read the BDF font");
    let (mut ascent, mut descent) = (0i32, 0i32);
    let mut glyphs: Vec<(u32, i32, Vec<u16>)> = Vec::new();
    let (mut code, mut advance, mut bbx) = (0u32, 0i32, [0i32; 4]);
    // The cell row the next bitmap line lands on, while a glyph's bitmap is read.
    let mut row: Option<i32> = None;
    let mut rows: Vec<u16> = Vec::new();
    for (at, line) in text.lines().enumerate() {
        let mut words = line.split_ascii_whitespace();
        let key = words.next().unwrap_or("");
        let mut number = || -> i32 {
            let word = words.next().and_then(|w| w.parse().ok());
            word.unwrap_or_else(|| panic!("{FONT}:{}: `{key}` needs a number", at + 1))
        };
        match key {
            "FONT_ASCENT" => ascent = number(),
            "FONT_DESCENT" => descent = number(),
            "ENCODING" => code = number() as u32,
            "DWIDTH" => advance = number(),
            "BBX" => bbx = [number(), number(), number(), number()],
            "BITMAP" => {
                assert!(
                    ascent + descent > 0,
                    "{FONT}: FONT_ASCENT and FONT_DESCENT come first"
                );
                rows = vec![0; (ascent + descent) as usize];
                row = Some(ascent - bbx[3] - bbx[1]);
            }
            "ENDCHAR" => {
                glyphs.push((code, advance, std::mem::take(&mut rows)));
                row = None;
            }
            hex => {
                let Some(at_row) = row else { continue };
                let bits = u32::from_str_radix(hex, 16).expect("a bitmap row is hexadecimal");
                // A row is left-aligned in whole bytes; the glyph box starts `bbx[2]` in.
                let aligned = (bits << (32 - 4 * hex.len() as u32)) >> (16 + bbx[2].max(0));
                assert!(
                    bbx[2] >= 0 && bbx[0] + bbx[2] <= 16,
                    "{FONT}: U+{code:04X} is wider than the 16 columns a row holds"
                );
                if let Some(slot) = usize::try_from(at_row).ok().and_then(|i| rows.get_mut(i)) {
                    *slot = aligned as u16;
                }
                row = Some(at_row + 1);
            }
        }
    }
    glyphs.sort_by_key(|g| g.0);
    let first = glyphs.first().expect("the font has a glyph").0;
    for (expected, (code, _, _)) in (first..).zip(&glyphs) {
        assert_eq!(*code, expected, "{FONT}: a glyph is out of sequence");
    }
    let line = ascent + descent;
    let mut out = String::new();
    writeln!(out, "pub const ASCENT: u32 = {ascent};").unwrap();
    writeln!(out, "pub const LINE: u32 = {line};").unwrap();
    writeln!(out, "pub const FIRST: u32 = {first};").unwrap();
    writeln!(
        out,
        "pub static GLYPHS: [(u8, [u16; {line}]); {}] = [",
        glyphs.len()
    )
    .unwrap();
    for (_, advance, rows) in &glyphs {
        writeln!(out, "    ({advance}, {rows:?}),").unwrap();
    }
    out.push_str("];\n");
    let directory = std::env::var_os("OUT_DIR").expect("OUT_DIR");
    #[cfg(feature = "vulkan-canvas")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        canvas_shaders(std::path::Path::new(&directory)).expect("bake Linux canvas shaders");
    }
    std::fs::write(std::path::Path::new(&directory).join("glyphs.rs"), out)
        .expect("write the table");
}

#[cfg(feature = "vulkan-canvas")]
fn canvas_shaders(directory: &std::path::Path) -> Result<(), String> {
    use exact_gpu_bake::{bake_vulkan, SpirvValidator};
    use exact_gpu_painter::{vertex_layout, DESTINATION_WGSL, PAINTER_WGSL};

    println!("cargo:rerun-if-env-changed=EXACT_SPIRV_VAL");
    let path = std::env::var_os("EXACT_SPIRV_VAL").unwrap_or_else(|| "spirv-val".into());
    let tool = SpirvValidator::open(&path)?;
    if std::path::Path::new(&path).is_file() {
        println!("cargo:rerun-if-changed={}", path.to_string_lossy());
    }
    let mut modules = Vec::new();
    for (name, source) in [
        ("paint.key", PAINTER_WGSL),
        ("destination.key", DESTINATION_WGSL),
    ] {
        let module = bake_vulkan(source, &[&[vertex_layout()]], &tool)?;
        std::fs::write(directory.join(name), module.reflection.key.0).map_err(|e| e.to_string())?;
        modules.push(module);
    }
    modules.sort_by_key(|m| m.reflection.key);
    let bytes = exact_gpu_manifest::encode_vulkan_manifest(&modules)?;
    println!("cargo:rerun-if-env-changed=EXACT_VULKAN_MANIFEST_SHA256");
    let digest = exact_gpu_manifest::sha256(&bytes)
        .map(|b| format!("{b:02x}"))
        .concat();
    if std::env::var("EXACT_VULKAN_MANIFEST_SHA256").as_deref() != Ok(&digest) {
        return Err(format!(
            "Rebuild the linked canvas with EXACT_VULKAN_MANIFEST_SHA256={digest}"
        ));
    }
    std::fs::write(directory.join("canvas.exm"), bytes).map_err(|e| e.to_string())
}
