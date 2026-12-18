//! Compare the same Contract plan and observed direction on the simulator and hostless engine.
#![cfg(target_os = "macos")]

use exact_apple_tool::{
    build::{self, Options},
    ledger,
    simulator::Simulator,
    Result,
};
use exact_core_engine::CoreEngine;
use exact_engine_api::Engine;
use std::fs;

fn fixture(source: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.contract");
    fs::write(&path, source).unwrap();
    fs::write(
        dir.path().join("app.json"),
        r#"{"app":{"id":"dev.exact.orientation","name":"Directions"},"orientation":"any"}"#,
    )
    .unwrap();
    (dir, path)
}

const SOURCE: &str = r#"routes nav:
  home "/":
    left "/left"
    conflict "/conflict"
    current "/current"
  notfound
component App:
  view:
    column:
      if top(nav).name == "home":
        column orientationlock="landscape-primary":
          text "Right"
      if top(nav).name == "left":
        column orientationlock="landscape-secondary":
          text "Left"
      if top(nav).name == "conflict":
        column orientationlock="landscape":
          text "One"
        column orientationlock="portrait":
          text "Two"
      if top(nav).name == "current":
        column orientationlock="current":
          text "Current"
"#;

#[test]
#[ignore = "builds a UIKit app and checks presented directions on an owned simulator"]
fn orientationlock_matches_hostless_masks_and_rotates_both_ways() -> Result<()> {
    let (_dir, path) = fixture(SOURCE);
    let product = build::build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "orientation-directions",
        &path,
    )?;
    let mut device = Simulator::named(&format!("orientation-{}", std::process::id()))?;
    device.install(&product)?;
    for (name, url) in [
        ("right", "/"),
        ("left", "/left"),
        ("conflict", "/conflict"),
        ("current", "/current"),
    ] {
        let (row, pid) = device.launch(
            &product,
            &format!("orientation-{name}.json"),
            &["--url", url, "--orientation-probe"],
        )?;
        device.stop(pid)?;
        eprintln!("{name}: {row}");
        let bits = |key: &str| row[key].as_u64().unwrap() as u8;
        let mut engine = CoreEngine::from_app(&path, 1).unwrap();
        engine.open(url).unwrap();
        let base = bits("manifest") & bits("platform");
        let state = engine
            .observe_orientation(bits("manifest"), bits("platform"), 1, bits("observed"))
            .unwrap();
        assert_eq!(bits("mask"), state.mask, "{name}: {row}");
        assert_eq!(bits("controller"), state.mask, "{name}: {row}");
        assert_eq!(bits("supported"), state.mask, "{name}: {row}");
        assert_eq!(state.mask & !base, 0, "{name}: {row}");
        match name {
            "right" | "left" => assert_eq!(row[name], true, "{row}"),
            "conflict" => assert_eq!(state.mask, base),
            _ => assert_eq!(state.mask, bits("observed")),
        }
    }
    device.delete()
}

#[test]
#[ignore = "links unsigned device specimens and reads live symbols after dead stripping"]
fn orientationlock_is_absent_from_hello_and_wake_only_products() -> Result<()> {
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    let hello = build::build_app_core(options, "hello")?;
    let (_wake, wake) =
        fixture("component App\n  view\n    column wakelock=\"screen\"\n      text \"Wake\"\n");
    let wake = build::build_app_from(options, "orientation-wake", &wake)?;
    let (_locked, locked) = fixture(
        "component App\n  view\n    column orientationlock=\"current\"\n      text \"Lock\"\n",
    );
    let locked = build::build_app_from(options, "orientation-lock", &locked)?;
    for (product, expected) in [(hello, false), (wake, false), (locked, true)] {
        let map = ledger::product_link_map(&product)?;
        let symbols = ledger::live_symbols(&map)?;
        for needle in ["_orientationlock", "WindowOrientation"] {
            assert_eq!(
                symbols
                    .iter()
                    .any(|name| String::from_utf8_lossy(name).contains(needle)),
                expected,
                "{needle} in {}",
                product.identifier
            );
        }
        eprintln!(
            "{}: {} executable bytes",
            product.identifier, product.executable_bytes
        );
    }
    Ok(())
}
