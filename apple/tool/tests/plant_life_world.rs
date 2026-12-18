//! End-to-end iOS Simulator build verification for `apps/plant-life` embedded Contract HUD
//! + baked Metal `WorldView` alongside strict P9 isolation for `apps/hello` (`LLP 1221.000` D4.3).

use exact_apple_tool::build::{self, Options};
use std::process::Command;

#[test]
#[ignore = "requires macOS Xcode + iOS Simulator SDK; builds full apps/plant-life and apps/hello .app bundles"]
fn plant_life_builds_embedded_hud_with_metal_world_and_hello_links_zero_world() {
    let sim = Options {
        simulator: true,
        development: false,
        reference: false,
    };

    let plant =
        build::build_app_core(sim, "plant-life").expect("build apps/plant-life for iOS Simulator");
    assert_eq!(
        plant.bundle.file_name().and_then(|name| name.to_str()),
        Some("Plant Life.app")
    );
    let plant_bin = &plant.executable;
    assert_eq!(
        plant_bin.file_name().and_then(|name| name.to_str()),
        Some("Plant Life")
    );
    assert!(
        plant_bin.is_file(),
        "missing Plant Life executable at {}",
        plant_bin.display()
    );
    let plant_bytes = std::fs::read(&plant_bin).expect("read Plant Life binary");
    assert_eq!(
        plant_bytes
            .windows(b"naga::".len())
            .filter(|w| *w == b"naga::")
            .count(),
        0
    );
    assert_eq!(
        plant_bytes
            .windows(b"@vertex".len())
            .filter(|w| *w == b"@vertex")
            .count(),
        0
    );
    assert_eq!(
        plant_bytes
            .windows(b"@fragment".len())
            .filter(|w| *w == b"@fragment")
            .count(),
        0
    );

    let plant_otool = Command::new("xcrun")
        .args(["otool", "-L", &plant_bin.display().to_string()])
        .output()
        .expect("otool plant-life");
    let plant_libs = String::from_utf8_lossy(&plant_otool.stdout);
    assert!(
        plant_libs.contains("Metal.framework"),
        "Plant Life must link Metal.framework: {plant_libs}"
    );

    assert!(plant_libs.contains("CoreHaptics.framework"), "{plant_libs}");
    for name in ["plant.ahap", "harvest.ahap"] {
        let file = format!("haptics/{name}");
        assert_eq!(
            std::fs::read(plant.bundle.join(&file)).unwrap(),
            std::fs::read(exact_apple_tool::root().join("apps/plant-life").join(file)).unwrap()
        );
    }

    let plant_plist = std::fs::read_to_string(plant.bundle.join("Info.plist"))
        .expect("read Plant Life Info.plist");
    assert!(
        plant_plist.contains("<key>CFBundleExecutable</key><string>Plant Life</string>"),
        "Plant Life Info.plist must name Plant Life executable"
    );
    assert!(
        plant_plist.contains("<key>CFBundleName</key><string>Plant Life</string>"),
        "Plant Life Info.plist must name Plant Life bundle"
    );
    assert!(
        plant_plist.contains(
            "<key>UISceneDelegateClassName</key><string>Plant_Life.SceneDelegate</string>"
        ),
        "Plant Life Info.plist must bind Plant_Life.SceneDelegate"
    );
    let plant_symbols = std::fs::read_to_string(plant.bundle.parent().unwrap().join("symbols.txt"))
        .expect("read Plant Life symbols.txt");
    assert!(
        plant_symbols.contains("10Plant_Life13SceneDelegate"),
        "Plant Life symbols must define Plant_Life.SceneDelegate matching Info.plist"
    );
    assert!(
        plant_symbols.contains("exact_snapshot_admits_canvas"),
        "Plant Life must link exact_snapshot_admits_canvas"
    );

    let hello = build::build_app_core(sim, "hello").expect("build apps/hello for iOS Simulator");
    let hello_symbols = std::fs::read_to_string(hello.bundle.parent().unwrap().join("symbols.txt"))
        .expect("read hello symbols.txt");
    assert!(
        !hello_symbols.contains("exact_snapshot_admits_canvas"),
        "P9: apps/hello must not link exact_snapshot_admits_canvas"
    );
    let hello_bin = &hello.executable;
    let hello_otool = Command::new("xcrun")
        .args(["otool", "-L", &hello_bin.display().to_string()])
        .output()
        .expect("otool hello");
    let hello_libs = String::from_utf8_lossy(&hello_otool.stdout);
    assert!(
        !hello_libs.contains("Metal.framework"),
        "P9: apps/hello must not link Metal.framework: {hello_libs}"
    );
    assert!(
        !hello_libs.contains("CoreHaptics.framework"),
        "{hello_libs}"
    );
    assert!(!hello_symbols.contains("take_haptics"));
    assert!(!hello.bundle.join("haptics").exists());
    let hello_bytes = std::fs::read(&hello_bin).expect("read hello binary");
    assert_eq!(
        hello_bytes
            .windows(b"exact_world_mount".len())
            .filter(|w| *w == b"exact_world_mount")
            .count(),
        0,
        "P9: apps/hello must link zero exact_world symbols"
    );
    println!(
        "PLANT_LIFE_APP={} ({} bytes) HELLO_APP={} ({} bytes)",
        plant.bundle.display(),
        plant_bytes.len(),
        hello.bundle.display(),
        hello_bytes.len()
    );
}
