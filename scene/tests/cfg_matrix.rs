//! Compile-matrix invariants and W1 seeds for `exact-scene`, shipping `#![no_std]`
//! `exact-apple-session`, and cross-OS `exact-apple-tool` (`LLP 1224.000` D1).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("scene sits under workspace root")
        .to_path_buf()
}

fn check_target_dir(name: &str) -> PathBuf {
    repo_root().join("target").join("cfg-matrix").join(name)
}

#[test]
fn seeded_exact_canvas_images_without_typography_fails_closed() {
    let root = repo_root();
    let out = Command::new("cargo")
        .current_dir(&root)
        .args(["check", "--offline", "--lib", "-p", "exact-scene", "--target-dir"])
        .arg(check_target_dir("images-no-typo"))
        .env("RUSTFLAGS", "--cfg exact_canvas_images")
        .output()
        .expect("spawn cargo check");
    assert!(!out.status.success(), "standalone --cfg exact_canvas_images must fail closed");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("exact_canvas_images requires exact_typography"),
        "expected explicit compile_error!, got:\n{stderr}"
    );
}

#[test]
fn exact_canvas_images_with_typography_compiles_cleanly() {
    let root = repo_root();
    let out = Command::new("cargo")
        .current_dir(&root)
        .args(["check", "--offline", "--lib", "-p", "exact-scene", "--target-dir"])
        .arg(check_target_dir("images-typo"))
        .env("RUSTFLAGS", "--cfg exact_canvas_images --cfg exact_typography")
        .output()
        .expect("spawn cargo check");
    assert!(
        out.status.success(),
        "paired exact_canvas_images + exact_typography failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn hosted_ios_scene_catalogues_compile_without_native_tables() {
    let out = Command::new("cargo")
        .current_dir(repo_root())
        .args([
            "check",
            "--offline",
            "--locked",
            "--lib",
            "--target",
            "aarch64-apple-ios",
            "-p",
            "exact-scene",
            "-p",
            "exact-scene-images",
            "--target-dir",
        ])
        .arg(check_target_dir("ios-hosted"))
        .env("RUSTFLAGS", "-D warnings")
        .output()
        .expect("check hosted iOS scenes");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn shipping_ios_no_std_session_and_apple_tool_compile_without_warnings() {
    let root = repo_root();
    let targets = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .expect("spawn rustup target list");
    assert!(targets.status.success(), "rustup target list failed");
    let installed = String::from_utf8_lossy(&targets.stdout);
    assert!(
        installed.lines().any(|line| line.trim() == "aarch64-apple-ios"),
        "aarch64-apple-ios target must be installed to verify the shipping no_std cell (fail-closed, never skip)"
    );

    let plan =
        contract::compile_path(&root.join("apps/hello/app.contract")).expect("compile apps/hello");
    let links_src = exact_core_link::emit(&plan).expect("emit hello links");
    let links_path =
        std::env::temp_dir().join(format!("exact-llp1224-hello-links-{}.rs", std::process::id()));
    fs::write(&links_path, links_src).expect("write generated hello links");

    let out = Command::new("cargo")
        .current_dir(&root)
        .args([
            "check",
            "--offline",
            "--lib",
            "--target",
            "aarch64-apple-ios",
            "-p",
            "exact-apple-session",
            "--config",
            "profile.dev.panic=\"abort\"",
            "--target-dir",
        ])
        .arg(check_target_dir("ios-no-std"))
        .env("EXACT_CORE_LINKS", &links_path)
        .env("RUSTFLAGS", "--cfg exact_core_product --cfg exact_core_no_std -D warnings")
        .output()
        .expect("spawn cargo check for exact-apple-session");
    let _ = fs::remove_file(&links_path);
    assert!(
        out.status.success(),
        "shipping exact-apple-session iOS no_std failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let tool = Command::new("cargo")
        .current_dir(&root)
        .args(["check", "--offline", "--lib", "-p", "exact-apple-tool", "--target-dir"])
        .arg(check_target_dir("apple-tool-lib"))
        .env("RUSTFLAGS", "-D warnings")
        .output()
        .expect("spawn cargo check for exact-apple-tool");
    assert!(
        tool.status.success(),
        "exact-apple-tool --lib -D warnings failed:\n{}",
        String::from_utf8_lossy(&tool.stderr)
    );
}

#[test]
fn seeded_std_leak_in_ios_no_std_crate_is_refused() {
    let seed_src =
        std::env::temp_dir().join(format!("exact-llp1224-nostd-seed-{}.rs", std::process::id()));
    let seed_out =
        std::env::temp_dir().join(format!("exact-llp1224-nostd-seed-{}.rlib", std::process::id()));
    fs::write(
        &seed_src,
        "#![cfg_attr(exact_core_no_std, no_std)]\npub fn leaked() { let _ = std::cell::OnceCell::<u8>::new(); }\n",
    )
    .expect("write seed");
    let out = Command::new("rustc")
        .args([
            "--edition=2021",
            "--crate-type=lib",
            "--target=aarch64-apple-ios",
            "-C",
            "panic=abort",
            "--cfg",
            "exact_core_no_std",
            "-D",
            "warnings",
            "-o",
        ])
        .arg(&seed_out)
        .arg(&seed_src)
        .output()
        .expect("spawn rustc");
    let _ = fs::remove_file(&seed_src);
    let _ = fs::remove_file(&seed_out);
    assert!(!out.status.success(), "seeded std leak in no_std must fail");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("std"), "expected unresolved std error, got:\n{stderr}");
}
