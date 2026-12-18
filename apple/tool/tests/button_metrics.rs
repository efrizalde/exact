#![cfg(target_os = "macos")]

use exact_apple_tool::simulator::{simctl, Simulator};
use std::path::Path;
use std::process::Command;

#[test]
#[ignore = "requires an iOS 26 simulator and an Apple build slot"]
fn button_metrics_match_independent_controls_before_mount() {
    let apple = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let binary = tmp.path().join("ButtonProbe");
    let sdk = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .unwrap();
    assert!(sdk.status.success());
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    // Count platform calls in the probe only. No instrumentation enters the host.
    let metrics = std::fs::read_to_string(apple.join("glass/ButtonMetrics.swift")).unwrap();
    let instrumented = tmp.path().join("ButtonMetrics.swift");
    let create = "let button = UIButton(type: .system)";
    assert_eq!(metrics.matches(create).count(), 1);
    std::fs::write(
        &instrumented,
        metrics.replace(create, &format!("Probe.didCapture()\n    {create}")),
    )
    .unwrap();
    let compiled = Command::new("xcrun")
        .args([
            "--sdk",
            "iphonesimulator",
            "swiftc",
            "-parse-as-library",
            "-swift-version",
            "5",
            "-sdk",
            String::from_utf8(sdk.stdout).unwrap().trim(),
            "-target",
            &format!("{arch}-apple-ios26.0-simulator"),
        ])
        .arg(apple.join("glass/ButtonConfiguration.swift"))
        .arg(apple.join("glass/ButtonEnvironment.swift"))
        .arg(apple.join("tool/tests/buttons/Startup.swift"))
        .arg(instrumented)
        .arg(apple.join("tool/tests/buttons/Probe.swift"))
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let owned;
    let id = match std::env::var("EXACT_TEST_BOOTED_SIMULATOR") {
        Ok(id) => id,
        Err(_) => {
            owned = Simulator::fresh_named("button-metrics").expect("owned simulator");
            owned.id.clone()
        }
    };
    let result = simctl(&["spawn", &id, binary.to_str().unwrap()]).unwrap();
    println!("{result}");
    assert!(result.contains("BUTTON_METRICS_PASSED 7938"), "{result}");
}

#[test]
#[ignore = "requires a stripped release Hello byte count from the parent revision"]
fn stripped_hello_adds_zero_button_bytes() {
    use exact_apple_tool::build::{build_core, Options};
    let expected: u64 = std::env::var("EXACT_BUTTON_HELLO_BASELINE")
        .expect("supply the parent's device core Hello executable_bytes")
        .parse()
        .unwrap();
    let hello = build_core(Options {
        simulator: false,
        development: false,
        reference: false,
    })
    .unwrap();
    assert_eq!(
        hello.executable_bytes, expected,
        "stripped device Hello changed"
    );
    let swift: u64 = hello
        .ledger
        .iter()
        .filter(|(k, _)| k.starts_with("swift:"))
        .map(|(_, bytes)| *bytes)
        .sum();
    let expected_swift: u64 = std::env::var("EXACT_BUTTON_HELLO_SWIFT")
        .expect("supply the parent's swift ledger total")
        .parse()
        .unwrap();
    println!("Hello executable={} Swift={swift}", hello.executable_bytes);
    assert_eq!(swift, expected_swift, "Hello Swift changed");
    let map = std::fs::read(hello.bundle.parent().unwrap().join("link.map")).unwrap();
    let map = String::from_utf8_lossy(&map);
    for symbol in [
        "exact_worker_button_metrics",
        "exact_session_button_metrics",
        "ButtonEnvironment",
        "ButtonSnapshot",
        "ButtonLeaf",
    ] {
        assert!(!map.contains(symbol), "Hello linked {symbol}");
    }
}
