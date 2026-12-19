use std::{fs, path::Path, process::Command};

/// Compile `files` (name and source) with `flags` and run the result.
pub fn compile_and_run(tag: &str, files: &[(&str, &str)], flags: &[&str]) -> std::process::Output {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("exact-screen-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let cache = manifest.join("../target/swift-cache");
    fs::create_dir_all(&cache).unwrap();
    let binary = dir.join("check");
    let mut compile = Command::new("xcrun");
    compile
        .args(["swiftc", "-module-cache-path"])
        .arg(&cache)
        .args(flags)
        .arg("-o")
        .arg(&binary);
    for (name, source) in files {
        let path = dir.join(name);
        fs::write(&path, source).unwrap();
        compile.arg(path);
    }
    let compile = compile.output().expect("xcrun swiftc runs");
    assert!(
        compile.status.success(),
        "swiftc failed for {tag}:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let result = Command::new(&binary).output().expect("the check runs");
    let _ = fs::remove_dir_all(&dir);
    result
}
