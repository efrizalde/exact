#![cfg(target_os = "macos")]

use exact_apple_tool::{build::emit_row_raster_list_links, root, Result};
use std::{fs, path::Path, process::Command};

fn compile_list_swift_object(dir: &Path, row_raster: bool) -> Result<String> {
    let scene_swift = dir.join("Scene.swift");
    let links_swift = dir.join("Links.swift");
    let bridge_h = dir.join("Bridge.h");
    let obj = dir.join(if row_raster { "raster.o" } else { "plain.o" });
    fs::write(&scene_swift, exact_scene::SWIFT).map_err(|e| e.to_string())?;
    fs::write(dir.join("Scene.h"), exact_scene::C_HEADER).map_err(|e| e.to_string())?;
    fs::write(&links_swift, emit_row_raster_list_links(row_raster)).map_err(|e| e.to_string())?;
    fs::write(&bridge_h, "#include \"Session.h\"\n#include \"Clock.h\"\n")
        .map_err(|e| e.to_string())?;

    let mut sources = vec![
        scene_swift,
        links_swift,
        root().join("apple/swift/App.swift"),
        root().join("apple/swift/Applier.swift"),
        root().join("apple/swift/ApplierTake.swift"),
        root().join("apple/swift/ApplierApply.swift"),
        root().join("apple/swift/Snapshot.swift"),
        root().join("apple/scene/SceneReads.swift"),
        root().join("apple/swift/Reports.swift"),
        root().join("apple/swift/RowRecycle.swift"),
    ];
    if row_raster {
        sources.extend([
            root().join("apple/row-raster/RowRasterShelf.swift"),
            root().join("apple/row-raster/RowRasterPainter.swift"),
            root().join("apple/row-raster/RasterRowHostView.swift"),
            root().join("apple/row-raster/RowRasterHost.swift"),
        ]);
    }

    let out = Command::new("xcrun")
        .args([
            "--sdk",
            "iphonesimulator",
            "swiftc",
            "-Osize",
            "-whole-module-optimization",
            "-parse-as-library",
            "-swift-version",
            "5",
            "-target",
            "arm64-apple-ios16.0-simulator",
            "-D",
            "REPORTS",
            "-D",
            "SCROLL",
            "-I",
        ])
        .arg(root().join("apple/include"))
        .arg("-I")
        .arg(dir)
        .arg("-import-objc-header")
        .arg(&bridge_h)
        .arg("-module-cache-path")
        .arg(root().join("target/swift-cache"))
        .args(["-c", "-o"])
        .arg(&obj)
        .args(&sources)
        .output()
        .map_err(|e| format!("xcrun swiftc failed to start: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "swiftc (row_raster={row_raster}) failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    let nm = Command::new("/usr/bin/nm")
        .arg(&obj)
        .output()
        .map_err(|e| format!("nm failed: {e}"))?;
    if !nm.status.success() {
        return Err(format!("nm exited {}", nm.status).into());
    }
    Ok(String::from_utf8_lossy(&nm.stdout).into_owned())
}

#[test]
fn row_raster_compiles_with_session_view_and_emits_zero_symbols_when_unselected() -> Result<()> {
    let plain_dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let plain_syms = compile_list_swift_object(plain_dir.path(), false)?;
    assert!(
        !plain_syms.contains("RowRaster"),
        "non-opted-in -Osize WMO object must contain 0 RowRaster symbols (P9)"
    );

    let raster_dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let raster_syms = compile_list_swift_object(raster_dir.path(), true)?;
    assert!(
        raster_syms.contains("RowRasterHost")
            && raster_syms.contains("RowRasterShelf")
            && raster_syms.contains("RowRasterPainter"),
        "opted-in build must link RowRasterHost, RowRasterShelf, and RowRasterPainter"
    );
    Ok(())
}
