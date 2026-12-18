use exact_apple_tool::{
    build::{self, Options},
    root, run,
    simulator::Simulator,
    strings, Result,
};
use std::{fs, time::Instant};

#[test]
#[ignore = "drives gesture commits, two-way sync and a spring-loaded drop and map panning on iOS Simulator through XCTest"]
fn apple_gestures_commit_and_two_way_sync_in_uikit() -> Result<()> {
    let tests = root().join("apple/tool/tests");
    let fixture = tests.join("gestures");
    let scratch = root()
        .join("target/apple-gestures-xctest")
        .join(std::process::id().to_string());
    let project = scratch.join("Observe.xcodeproj");
    let scheme = "xcshareddata/xcschemes/Observe.xcscheme";
    fs::create_dir_all(project.join(scheme).parent().unwrap()).map_err(|e| e.to_string())?;
    let template = tests.join("dialog_access/Observe.xcodeproj");
    for file in ["project.pbxproj", scheme] {
        fs::copy(template.join(file), project.join(file)).map_err(|e| e.to_string())?;
    }
    fs::copy(fixture.join("Observe.swift"), scratch.join("Observe.swift"))
        .map_err(|e| e.to_string())?;

    let app_dir = root().join("apps/apple-gestures");
    let source = app_dir.join("app.contract");
    let mut products = Vec::new();
    for development in [true, false] {
        products.push(build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "apple-gestures",
            &source,
        )?);
    }

    for name in ["spring-links", "map-overlay", "hold-press", "delete-rows"] {
        let mut source = fixture.join(name).join("app.contract");
        let photo = include_bytes!("list/row_recycle/assets/card.png");
        if name == "spring-links" {
            let app = scratch.join(name);
            fs::create_dir_all(app.join("assets")).map_err(|e| e.to_string())?;
            fs::copy(&source, app.join("app.contract")).map_err(|e| e.to_string())?;
            fs::write(app.join("assets/card.png"), photo).map_err(|e| e.to_string())?;
            source = app.join("app.contract");
        }
        let product = build::build_app_core_from(
            Options {
                simulator: true,
                development: false,
                reference: false,
            },
            name,
            &source,
        )?;
        if name == "spring-links" {
            assert_eq!(
                fs::read(product.bundle.join("assets/card.png")).unwrap(),
                photo
            );
        }
        products.push(product);
    }

    let started = Instant::now();
    let mut device =
        Simulator::named_for_automation(&format!("apple-gestures-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        for product in &products {
            device.install(product)?;
        }
        let destination = format!("id={}", device.id);
        let derived = scratch.join("build");
        let command = strings(&[
            "-project",
            project
                .to_str()
                .ok_or("XCTest project path must be UTF-8")?,
            "-scheme",
            "Observe",
            "-derivedDataPath",
            derived
                .to_str()
                .ok_or("XCTest products path must be UTF-8")?,
            "-destination",
            &destination,
            "-jobs",
            "8",
            "-parallel-testing-enabled",
            "NO",
            "ARCHS=arm64",
            "CODE_SIGNING_ALLOWED=NO",
            "test",
        ]);
        let report = run("xcodebuild", &command)?;
        for line in report
            .lines()
            .filter(|line| line.contains("Test Case") || line.contains("Executed "))
        {
            eprintln!("{line}");
        }
        Ok(())
    })();
    let deleted = device.delete();
    let _ = fs::remove_dir_all(&scratch);
    eprintln!("UIKit gestures XCTest: {:.2?}", started.elapsed());
    result?;
    deleted
}
