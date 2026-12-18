use super::*;

const IMAGE_PIXELS: &str = include_str!("../../../../apple/image-pipeline/ImagePixels.swift");
const IMAGES: &str = include_str!("../../swift/Images.swift");

/// Runs the app-file check of `image_extension_follows_the_local_title_bar_with_one_bitmap`
/// over the loader built from `pixels` and `images`.
fn check_app_files(pixels: &str, images: &str) -> std::process::Output {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.swift");
    let program = [
        pixels,
        include_str!("../../swift/IdentifiedView.swift"),
        include_str!("../../swift/Borders.swift"),
        images,
        include_str!("AppImageFiles.swift"),
        "MainActor.assumeIsolated { try! MacImageLoader.checkAppFiles() }\n",
    ];
    fs::write(&source, program.concat()).unwrap();
    let header = dir.path().join("Scene.h");
    fs::write(&header, exact_scene_images::C_HEADER).unwrap();
    Command::new("xcrun")
        .args(["swift", "-import-objc-header"])
        .arg(header)
        .arg(source)
        .output()
        .unwrap()
}

#[test]
#[ignore = "compiles the AppKit image loader once for each seeded mutation"]
fn seeded_app_image_files_are_read_afresh_inside_their_roots() {
    let unmutated = check_app_files(IMAGE_PIXELS, IMAGES);
    assert!(
        unmutated.status.success(),
        "{}",
        String::from_utf8_lossy(&unmutated.stderr)
    );
    let seeds = [
        (
            "bundle lookup",
            IMAGES,
            "if relPath.utf8.starts(with: \"app:/\".utf8) {",
            "if false {",
            "unexpectedly raised an error",
        ),
        (
            "recycled app file",
            IMAGES,
            "      !source.utf8.starts(with: \"app:/\".utf8),\n",
            "",
            "a recycled row kept a file the app can replace",
        ),
        (
            "unresolved root",
            IMAGE_PIXELS,
            "realpath(root.base, nil)",
            "strdup(root.base)",
            "unexpectedly raised an error",
        ),
        (
            "parent component",
            IMAGE_PIXELS,
            "$0 != \"..\"",
            "true",
            "was not refused with NSCocoaErrorDomain 258",
        ),
    ];
    std::thread::scope(|scope| {
        let runs = seeds.map(|(seed, source, from, to, refusal)| {
            assert_eq!(source.matches(from).count(), 1, "{seed}");
            let mutated = source.replacen(from, to, 1);
            let run = scope.spawn(move || {
                if source == IMAGES {
                    check_app_files(IMAGE_PIXELS, &mutated)
                } else {
                    check_app_files(&mutated, IMAGES)
                }
            });
            (seed, refusal, run)
        });
        for (seed, refusal, run) in runs {
            let output = run.join().unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !output.status.success() && stderr.contains(refusal),
                "{seed}: {stderr}"
            );
        }
    });
}
