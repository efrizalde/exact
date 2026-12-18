//! The native-only products and the default entry, judged by their release link maps.
#![cfg(any(target_os = "linux", target_os = "macos"))]
mod bundle;
mod common;
#[cfg(target_os = "macos")]
#[path = "links/metal.rs"]
mod metal;
#[cfg(target_os = "linux")]
#[path = "links/vulkan.rs"]
mod vulkan;
#[cfg(target_os = "linux")]
#[path = "bundle/wharf.rs"]
mod wharf;

use std::path::PathBuf;
use std::process::Command;

type Check = Result<(), String>;

/// Where the examples are built: a directory of this workspace's target.
fn target() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/links")
}

/// The variable whose value at build time is `wharf-metal`'s manifest pin.
const METAL_PIN: &str = "EXACT_WHARF_METAL_MANIFEST_SHA256";

/// `example`'s map, the symbols the linker kept in it, and the binary Cargo
/// reported, copied aside: built with the host's wgpu screen (its default
/// features) or without it.
fn linked(example: &str, wgpu: bool) -> Result<(String, String, PathBuf), String> {
    linked_with(example, wgpu, None)
}

/// As `linked`, built with `pin` as its `METAL_PIN` and its copies named for
/// it. Without one the variable is removed: a build never takes the pin of
/// the environment the test runs in.
fn linked_with(
    example: &str,
    wgpu: bool,
    pin: Option<&str>,
) -> Result<(String, String, PathBuf), String> {
    let screens = ["-alone", ""][usize::from(wgpu)];
    let built = format!(
        "{example}{screens}{}",
        ["", "-pinned"][usize::from(pin.is_some())]
    );
    let map = target().join(format!("{built}.map"));
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../Cargo.toml");
    let helper = manifest.with_file_name("scripts").join("artifact.mjs");
    #[cfg(target_os = "macos")]
    let flags = vec![format!("-Clink-arg=-Wl,-map,{}", map.display())];
    #[cfg(target_os = "linux")]
    let flags = vec![
        "-Clink-arg=-fuse-ld=lld".into(),
        format!("-Clink-arg=-Wl,-Map={},--no-demangle", map.display()),
    ];
    let mut build = Command::new("bun");
    match pin {
        Some(pin) => build.env(METAL_PIN, pin),
        None => build.env_remove(METAL_PIN),
    };
    let out = build
        .env_remove("EXACT_VULKAN_MANIFEST_SHA256")
        .arg(helper)
        .args(["--name", example, "--kind", "example", "--executable", "--"])
        .args([
            "rustc",
            "--offline",
            "--release",
            "-j",
            "4",
            "-p",
            "exact-game-native",
            "--example",
            example,
        ])
        .args((!wgpu).then_some("--no-default-features"))
        .arg("--manifest-path")
        .arg(&manifest)
        .arg("--target-dir")
        .arg(target())
        .arg("--")
        .args(flags)
        .output()
        .map_err(|e| format!("building {example}: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let text = std::fs::read(&map).map_err(|e| format!("{}: {e}", map.display()))?;
    // C strings in the map are bytes of their own.
    let text = String::from_utf8_lossy(&text);
    // Only the symbols kept: the map lists those stripped after them.
    #[cfg(target_os = "linux")]
    let kept = String::new();
    #[cfg(target_os = "macos")]
    let kept = text
        .split("# Symbols:")
        .nth(1)
        .and_then(|s| s.split("# Dead Stripped Symbols:").next())
        .ok_or("the map lists no symbols")?
        .to_string();
    let path = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
    // The next build of the example, with the other screens, replaces it.
    let binary = target().join(format!("{built}.bin"));
    std::fs::copy(path.trim_end(), &binary).map_err(|e| format!("{}: {e}", binary.display()))?;
    Ok((text.into_owned(), kept, binary))
}

/// The binary's bytes with its symbols stripped.
fn stripped(binary: &std::path::Path) -> u64 {
    let bare = binary.with_extension("stripped");
    let mut strip = Command::new("strip");
    let status = strip.arg("-o").arg(&bare).arg(binary).status();
    let status = status.expect("strip runs");
    assert!(status.success(), "strip refused {}", binary.display());
    bare.metadata().unwrap().len()
}

/// The crate whose code a mangled Rust symbol is: its path's root, the first
/// crate in it. A generic of another crate instantiated with this one's types,
/// or a literal the linker merged, is not this crate's code.
fn root(symbol: &str) -> Option<&str> {
    let path = symbol.trim_start_matches('_').strip_prefix('R')?;
    let at = path.find('C')?;
    let mut rest = &path[at + 1..];
    if let Some(after) = rest.strip_prefix('s') {
        rest = &after[after.find('_')? + 1..];
    }
    let digits = rest.find(|c: char| !c.is_ascii_digit())?;
    let len: usize = rest[..digits].parse().ok()?;
    rest.get(digits..digits + len)
}

#[test]
fn a_symbol_is_its_root_crates() {
    let own = "__RNvMs_NtCs90U8edS3wE1_15exact_gpu_metal6window4next";
    let instance = "__RNvMsn_NtCs6SjEax68zxx_5alloc4syncINtB5_3ArcNtCs90U8edS3wE1_15exact_gpu_metal4LinkE9drop_slowCs90U8edS3wE1_15exact_gpu_metal";
    assert_eq!(root(own), Some("exact_gpu_metal"));
    assert_eq!(root(instance), Some("alloc"));
    assert_eq!(root("literal string: exact_gpu_metal"), None);
}

#[test]
fn sound_leaves_screen_selection_to_the_game() {
    let tree = Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "tree",
            "--locked",
            "--offline",
            "-p",
            "exact-game-native-sound",
            "--edges",
            "normal",
            "--prefix",
            "none",
        ])
        .output()
        .unwrap();
    assert!(
        tree.status.success(),
        "{}",
        String::from_utf8_lossy(&tree.stderr)
    );
    let crates = String::from_utf8(tree.stdout).unwrap();
    assert!(crates
        .lines()
        .any(|line| line.starts_with("exact-game-native ")));
    assert!(!crates
        .lines()
        .any(|line| line.starts_with("exact-gpu-wgpu ")));
}
